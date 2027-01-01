//! Email routines: watches the user's inbox over IMAP and starts a routine when a
//! matching email arrives. Only reads; marks nothing. Polling needs no public address.

use crate::db::Routine;
use crate::runner::App;
use async_imap::types::Fetch;
use futures_util::TryStreamExt;
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

const EVERY: Duration = Duration::from_secs(60);
/// Bytes read per email. Enough for the text; big attachments are cut.
const SIZE: usize = 300_000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Mailbox {
    /// imap.example.com, or with a port
    pub host: String,
    pub user: String,
    /// Vault secret with the (app) password.
    pub secret: String,
}

type Session = async_imap::Session<TlsStream<TcpStream>>;

pub fn mailbox(app: &App) -> Option<Mailbox> {
    serde_json::from_str(&app.db.value("mail")?).ok()
}

/// Trusts what the operating system trusts.
pub fn tls() -> Result<Arc<tokio_rustls::rustls::ClientConfig>, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    use tokio_rustls::rustls::{crypto::aws_lc_rs, ClientConfig};
    let b = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider())).with_safe_default_protocol_versions();
    let b = b.and_then(|b| b.with_platform_verifier()).map_err(|e| e.to_string())?;
    Ok(Arc::new(b.with_no_client_auth()))
}

pub async fn connect(m: &Mailbox, password: &str) -> Result<Session, String> {
    let (host, port) = match m.host.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| "Bad port")?),
        None => (m.host.as_str(), 993),
    };
    let work = async {
        let tcp = TcpStream::connect((host, port)).await.map_err(|e| format!("Can't reach {host}: {e}"))?;
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| "Bad server name")?;
        let stream = tokio_rustls::TlsConnector::from(tls()?).connect(name, tcp).await.map_err(|e| format!("No secure connection to {host}: {e}"))?;
        let mut client = async_imap::Client::new(stream);
        client.read_response().await.map_err(|e| e.to_string())?.ok_or("The mail server hung up")?; // its greeting
        client.login(&m.user, password).await.map_err(|(e, _)| match e {
            async_imap::error::Error::No(_) => "The mail server refused the login. Check the address. Most providers need an app password, not your normal one.".to_string(),
            e => format!("The mail login failed: {e}"),
        })
    };
    tokio::time::timeout(Duration::from_secs(30), work).await.map_err(|_| "The mail server took too long")?
}

pub fn start(app: Arc<App>) {
    tokio::spawn(async move {
        loop {
            match poll(&app).await {
                Ok(on) => app.set_link("mail", if on { "Connected" } else { "Ready. It starts with your first email routine." }),
                Err(e) => {
                    eprintln!("Email: {e}");
                    app.set_link("mail", &e);
                }
            }
            let _ = tokio::time::timeout(EVERY, app.mail_changed.notified()).await;
        }
    });
}

/// Checks for new mail once. False when no routine needs it.
async fn poll(app: &Arc<App>) -> Result<bool, String> {
    let Some(m) = mailbox(app) else { return Ok(false) };
    if !app.db.routines(None).iter().any(|r| r.mail_from.is_some() && r.enabled) {
        app.db.delete_value("mail_seen"); // later routines start with new mail, not a backlog
        return Ok(false);
    }
    let password = app.secret(&m.secret).ok_or_else(|| format!("The Vault can't open {}", m.secret))?;
    let mut s = connect(&m, &password).await?;
    let work = read_new(app, &m, &mut s);
    let done = tokio::time::timeout(Duration::from_secs(300), work).await.map_err(|_| "The mail server took too long".to_string())?;
    let _ = tokio::time::timeout(Duration::from_secs(5), s.logout()).await;
    done.map(|_| true)
}

async fn read_new(app: &Arc<App>, m: &Mailbox, s: &mut Session) -> Result<(), String> {
    let inbox = s.examine("INBOX").await.map_err(|e| e.to_string())?;
    let next = inbox.uid_next.ok_or("This mail server doesn't number its emails")?;
    // UIDs only mean something for this mailbox and this UIDVALIDITY.
    let id = format!("{}@{} {}", m.user, m.host, inbox.uid_validity.unwrap_or(0));
    let save = |uid: u32| app.db.set_value("mail_seen", &format!("{id} {uid}"));
    let seen = app.db.value("mail_seen").and_then(|v| v.strip_prefix(&format!("{id} "))?.parse::<u32>().ok());
    let Some(mut seen) = seen else {
        save(next.saturating_sub(1));
        return Ok(());
    };
    while seen + 1 < next {
        let to = (seen + 25).min(next - 1);
        let query = format!("(UID BODY.PEEK[]<0.{SIZE}>)");
        let got = s.uid_fetch(format!("{}:{to}", seen + 1), query).await.map_err(|e| e.to_string())?;
        let mut mails: Vec<Fetch> = got.try_collect().await.map_err(|e| e.to_string())?;
        mails.sort_by_key(|f| f.uid);
        for f in &mails {
            let (Some(uid), Some(raw)) = (f.uid, f.body()) else { continue };
            if uid <= seen {
                continue;
            }
            if !deliver(app, raw) {
                return Ok(()); // the Bot is busy: this email again next time
            }
            save(uid);
        }
        seen = to;
        save(seen);
    }
    Ok(())
}

/// Starts every routine this email matches. False if one of their Bots has too much queued.
fn deliver(app: &Arc<App>, raw: &[u8]) -> bool {
    let Some(mail) = read(raw) else { return true };
    let hits: Vec<Routine> = app.db.routines(None).into_iter().filter(|r| r.enabled && mail.matches(r)).collect();
    if hits.iter().any(|r| app.queued(&r.bot_id) >= 20) {
        return false;
    }
    for r in hits {
        app.fire(&r, Some(&mail.text), false);
    }
    true
}

struct Mail {
    from: String,
    subject: String,
    /// What the Bot gets.
    text: String,
}

impl Mail {
    fn matches(&self, r: &Routine) -> bool {
        let Some(from) = &r.mail_from else { return false };
        let subject = r.mail_subject.as_deref().unwrap_or("");
        crate::approvals::glob(from, &self.from) && self.subject.to_lowercase().contains(&subject.to_lowercase())
    }
}

fn read(raw: &[u8]) -> Option<Mail> {
    let m = MessageParser::default().parse(raw)?;
    // One line each, so a header can't fake another one.
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let sender = m.from().and_then(|a| a.first());
    let from = line(sender.and_then(|a| a.address()).unwrap_or(""));
    let name = line(sender.and_then(|a| a.name()).unwrap_or(""));
    let subject = line(m.subject().unwrap_or(""));
    let date = m.date().map(|d| d.to_rfc3339()).unwrap_or_default();
    let files: Vec<String> = m.attachments().filter_map(|a| a.attachment_name()).map(line).collect();
    let files = if files.is_empty() { String::new() } else { format!("\nAttachments (not included): {}", files.join(", ")) };
    let body: String = m.body_text(0).unwrap_or_default().trim().chars().take(20_000).collect();
    let text = format!("From: {name} <{from}>\nDate: {date}\nSubject: {subject}{files}\n\n{body}");
    Some(Mail { from, subject, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(from: &str, subject: &str) -> Routine {
        Routine {
            id: String::new(), bot_id: String::new(), name: String::new(), cron: String::new(), hook_key: None, webhook: false,
            mail_from: Some(from.into()), mail_subject: Some(subject.into()), instruction: String::new(), enabled: true, last_run_at: None, created_at: 0,
        }
    }

    #[test]
    fn reads_and_matches() {
        let m = read(b"From: =?utf-8?q?Ren=C3=A9?= <Office@School.example>\r\nSubject: Snow\r\n day\r\nDate: Thu, 31 Dec 2026 08:00:00 +0000\r\nContent-Type: text/html\r\n\r\n<p>No <b>school</b></p>").unwrap();
        assert!(m.text.starts_with("From: Ren\u{e9} <Office@School.example>\n"), "{}", m.text);
        assert!(m.text.contains("Subject: Snow day\n") && m.text.contains("No school"), "{}", m.text);
        assert!(m.matches(&routine("*@school.example", "")));
        assert!(m.matches(&routine("office@school.example", "SNOW")));
        assert!(m.matches(&routine("*", "")));
        assert!(!m.matches(&routine("*@other.example", "")));
        assert!(!m.matches(&routine("*@school.example", "invoice")));
        // The address counts, not the name next to it.
        let fake = read(b"From: \"office@school.example\" <x@evil.example>\r\n\r\nhi").unwrap();
        assert!(!fake.matches(&routine("*@school.example", "")));
    }
}
