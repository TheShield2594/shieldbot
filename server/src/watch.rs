//! The primary Bot tells the user when a connection stops working, before they need it.

use crate::runner::App;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DOWN_FOR: Duration = Duration::from_secs(3600);

/// What the primary Bot says about an app that signed the user out.
fn signed_out(app: &App, name: &str, label: &str) -> String {
    let own = app.db.app(name).is_some_and(|a| !crate::directory::has(&a.name, &a.url));
    if own {
        format!("{label} signed me out, so your Bots can't use it. To fix it, open Settings, Apps, and press Sign in next to it.")
    } else {
        // The chat only links plain words.
        let plain = label.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-');
        let word = if plain { label.to_lowercase() } else { name.to_string() };
        format!("{label} signed me out, so your Bots can't use it. [Connect {label} again](/?app={word})")
    }
}

fn tell(app: &Arc<App>, text: &str) {
    if let Some(b) = app.db.bots().into_iter().find(|b| b.primary) {
        app.say(&b.id, text, false);
        crate::push::notify(app, &b.id, text.split(" [").next().unwrap_or(text));
    }
}

/// Settings shows other texts only when something is wrong.
fn fine(status: &str) -> bool {
    status.is_empty() || ["Connected", "Connecting"].contains(&status) || status.starts_with("Ready.")
}

pub fn start(app: Arc<App>) {
    let a = app.clone();
    tokio::spawn(async move {
        let mut down: [(&str, &str, Option<Instant>, bool); 2] = [("slack", "Slack", None, false), ("mail", "Your mailbox", None, false)];
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let gone = std::mem::take(&mut *a.signed_out.lock().unwrap());
            for (name, label) in gone {
                tell(&a, &signed_out(&a, &name, &label));
                a.send(serde_json::json!({ "type": "apps" }));
            }
            for (link, label, since, told) in &mut down {
                let status = a.link(link);
                if status != "Connecting" && fine(&status) {
                    (*since, *told) = (None, false);
                } else if !fine(&status) && since.get_or_insert_with(Instant::now).elapsed() > DOWN_FOR && !*told {
                    *told = true;
                    tell(&a, &format!("{label} hasn't been connected for an hour: {status}. See Settings, Connections."));
                }
            }
        }
    });
    // Renews sign-ins that no Bot has used for a while. Some end when they sit idle.
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            for c in app.db.apps().iter().filter(|c| c.signed_in) {
                let _ = crate::oauth::token(&app, &c.name, None).await;
            }
            let _ = crate::composio::refresh(&app).await;
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn link_texts() {
        for s in ["", "Connected", "Connecting", "Ready. It starts with your first email routine."] {
            assert!(super::fine(s));
        }
        assert!(!super::fine("Can't reach Slack"));
    }
}
