//! Slack: message a Bot in a DM, or mention it in a channel. Uses Socket Mode, an outgoing
//! connection, so it needs no public address. Only one Slack member, the user, is obeyed.

use crate::db::Message;
use crate::runner::App;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::{connect_async_tls_with_config, tungstenite::Message as Frame, Connector};

#[derive(Clone, Serialize, Deserialize)]
pub struct Slack {
    /// The Bot that answers.
    pub bot: String,
    /// The user's Slack member ID. Everyone else is refused.
    pub member: String,
    /// Vault secrets: the xoxb- and xapp- tokens.
    pub bot_token: String,
    pub app_token: String,
}

pub fn config(app: &App) -> Option<Slack> {
    serde_json::from_str(&app.db.value("slack")?).ok()
}

/// Calls Slack's API with one of the two tokens.
async fn call(app: &App, secret: &str, method: &str, body: Value) -> Result<Value, String> {
    let base = std::env::var("SLACK_API_URL").unwrap_or("https://slack.com/api".into());
    let token = app.secret(secret).ok_or_else(|| format!("The Vault can't open {secret}"))?;
    let req = app.http.post(format!("{base}/{method}")).timeout(Duration::from_secs(20)).bearer_auth(token);
    let res = req.header("content-type", "application/json; charset=utf-8").body(body.to_string()).send().await.map_err(|_| "Can't reach Slack")?;
    let v: Value = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or("Slack sent an unreadable answer")?;
    if v["ok"] == true { Ok(v) } else { Err(format!("Slack said: {}", v["error"].as_str().unwrap_or("unknown error"))) }
}

/// Tries both tokens, so mistakes show up in Settings right away.
pub async fn check(app: &App, s: &Slack) -> Result<(), String> {
    call(app, &s.bot_token, "auth.test", json!({})).await.map_err(|e| format!("Bot token: {e}"))?;
    call(app, &s.app_token, "apps.connections.open", json!({})).await.map_err(|e| format!("App token: {e}"))?;
    Ok(())
}

pub fn start(app: Arc<App>) {
    tokio::spawn(async move {
        // Slack repeats events it thinks we missed.
        let mut seen = VecDeque::new();
        let mut pause = 1;
        loop {
            let Some(s) = config(&app) else {
                app.set_link("slack", "");
                app.slack_changed.notified().await;
                continue;
            };
            app.set_link("slack", "Connecting");
            let began = std::time::Instant::now();
            let end = tokio::select! {
                r = listen(&app, &s, &mut seen) => r,
                _ = app.slack_changed.notified() => { pause = 1; continue }
            };
            if began.elapsed() > Duration::from_secs(60) {
                pause = 1;
            }
            if let Err(e) = end {
                eprintln!("Slack: {e}");
                app.set_link("slack", &e);
            }
            let _ = tokio::time::timeout(Duration::from_secs(pause), app.slack_changed.notified()).await;
            pause = (pause * 2).min(300);
        }
    });
}

async fn listen(app: &Arc<App>, s: &Slack, seen: &mut VecDeque<String>) -> Result<(), String> {
    let open = call(app, &s.app_token, "apps.connections.open", json!({})).await?;
    let url = open["url"].as_str().ok_or("Slack sent no address")?;
    let connect = connect_async_tls_with_config(url, None, false, Some(Connector::Rustls(crate::mail::tls()?)));
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(20), connect).await.map_err(|_| "Slack took too long")?.map_err(|e| e.to_string())?;
    loop {
        // Slack pings often. Silence means the connection died.
        let frame = tokio::time::timeout(Duration::from_secs(120), ws.next()).await.map_err(|_| "Lost the connection to Slack")?;
        let text = match frame {
            None | Some(Ok(Frame::Close(_))) => return Ok(()),
            Some(Err(e)) => return Err(e.to_string()),
            Some(Ok(Frame::Text(t))) => t,
            Some(Ok(_)) => continue,
        };
        let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
        if let Some(id) = v["envelope_id"].as_str() {
            ws.send(Frame::text(json!({ "envelope_id": id }).to_string())).await.map_err(|e| e.to_string())?;
        }
        match v["type"].as_str() {
            Some("hello") => app.set_link("slack", "Connected"),
            Some("disconnect") => return Ok(()), // Slack moves connections now and then
            Some("events_api") => {
                let id = v["payload"]["event_id"].as_str().unwrap_or("").to_string();
                if !seen.contains(&id) {
                    seen.push_back(id);
                    if seen.len() > 500 {
                        seen.pop_front();
                    }
                    message(app, s, &v["payload"]["event"]);
                }
            }
            Some("interactive") => press(app, s, &v["payload"]),
            _ => {}
        }
    }
}

/// Someone wrote to the Bot.
fn message(app: &Arc<App>, s: &Slack, e: &Value) {
    let dm = e["type"] == "message" && e["channel_type"] == "im";
    let mention = e["type"] == "app_mention";
    // Edits, joins, and the like have a subtype. A message with a file is still a message.
    let plain = e["subtype"].is_null() || e["subtype"] == "file_share";
    if !(dm || mention) || !plain || !e["bot_id"].is_null() {
        return;
    }
    let (Some(from), Some(channel), Some(ts)) = (e["user"].as_str(), e["channel"].as_str(), e["ts"].as_str()) else { return };
    // Channels: answer in a thread. DMs: only if the user started one.
    let thread = e["thread_ts"].as_str().or(mention.then_some(ts)).unwrap_or("");
    let via = format!("slack:{channel}:{thread}");
    if from != s.member {
        if dm {
            tell(app, &via, &format!("I only answer my owner. If that's you, set your member ID to {from} in SuperBot's Settings, under Connections."));
        }
        return;
    }
    let text = plain_text(e["text"].as_str().unwrap_or(""));
    let files: Vec<Value> = e["files"].as_array().into_iter().flatten().take(crate::files::MAX_PER_MESSAGE).cloned().collect();
    let Some(bot) = app.db.bot(&s.bot).or_else(|| app.db.bots().into_iter().find(|b| b.primary)) else { return };
    if text.is_empty() && files.is_empty() {
        return;
    }
    if text.eq_ignore_ascii_case("stop") {
        app.stop(&bot.id);
        return tell(app, &via, "Stopping.");
    }
    if app.queued(&bot.id) >= 20 {
        return tell(app, &via, "I have too much queued. Try again later.");
    }
    if files.is_empty() {
        return deliver(app, &bot.id, &via, &text, &[]);
    }
    let (app, s) = (app.clone(), s.clone());
    tokio::spawn(async move {
        let mut got = Vec::new();
        for f in &files {
            match fetch(&app, &s, &bot.id, f).await {
                Ok(f) => got.push(f),
                Err(e) => tell(&app, &via, &format!("I couldn't get {}: {e}", f["name"].as_str().unwrap_or("a file"))),
            }
        }
        if !got.is_empty() || !text.is_empty() {
            deliver(&app, &bot.id, &via, &text, &got);
        }
    });
}

fn deliver(app: &Arc<App>, bot_id: &str, via: &str, text: &str, files: &[Value]) {
    let m = app.db.add_message_files(bot_id, "user", text, Some("queued"), files);
    app.db.set_via(m.id, via);
    app.push_message(&m);
    app.enqueue(Message { via: Some(via.into()), ..m });
}

const SCOPES: &str = "Slack didn't allow it. Add the scopes files:read and files:write to your Slack app and install it again (docs/connections.md)";

/// Saves a file someone attached in Slack.
async fn fetch(app: &App, s: &Slack, bot_id: &str, f: &Value) -> Result<Value, String> {
    let link = f["url_private_download"].as_str().or(f["url_private"].as_str()).unwrap_or("");
    let url = reqwest::Url::parse(link).map_err(|_| "Slack sent no address for it")?;
    // The token goes to Slack only. Files kept elsewhere, like Google Drive, have other addresses.
    let slack = url.scheme() == "https" && url.host_str().is_some_and(|h| h.ends_with(".slack.com"));
    if !slack && !std::env::var("SLACK_API_URL").is_ok_and(|b| link.starts_with(&b)) {
        return Err("it isn't stored in Slack".into());
    }
    let token = app.secret(&s.bot_token).ok_or("the Vault can't open the token")?;
    let res = app.http.get(url).timeout(Duration::from_secs(600)).bearer_auth(token).send().await.map_err(|_| "can't reach Slack")?;
    // Without the scope, Slack answers with its login page.
    let page = res.headers().get("content-type").and_then(|t| t.to_str().ok()).is_some_and(|t| t.starts_with("text/html"));
    if !res.status().is_success() || page && f["mimetype"] != "text/html" {
        return Err(SCOPES.into());
    }
    crate::files::save(app, bot_id, f["name"].as_str().unwrap_or("file"), Box::pin(res.bytes_stream())).await
}

/// Puts a Bot's file into the conversation.
async fn send_file(app: &App, s: &Slack, via: &str, bot_id: &str, f: &Value) -> Result<(), String> {
    let (channel, thread) = target(via).ok_or("no conversation")?;
    let (path, f) = crate::files::find(app, bot_id, f["id"].as_str().unwrap_or("")).ok_or("it's gone")?;
    let name = f["name"].as_str().unwrap_or("file");
    let base = std::env::var("SLACK_API_URL").unwrap_or("https://slack.com/api".into());
    let token = app.secret(&s.bot_token).ok_or("the Vault can't open the token")?;
    let mut url = reqwest::Url::parse(&format!("{base}/files.getUploadURLExternal")).map_err(|e| e.to_string())?;
    url.query_pairs_mut().append_pair("filename", name).append_pair("length", &f["size"].to_string());
    let res = app.http.get(url).timeout(Duration::from_secs(20)).bearer_auth(token).send().await.map_err(|_| "can't reach Slack")?;
    let v: Value = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let Some(to) = v["upload_url"].as_str().filter(|_| v["ok"] == true) else {
        return Err(if v["error"] == "missing_scope" { SCOPES.into() } else { format!("Slack said: {}", v["error"].as_str().unwrap_or("unknown error")) });
    };
    let data = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    let sent = app.http.post(to).timeout(Duration::from_secs(600)).body(data).send().await.map_err(|_| "the upload to Slack was cut off")?;
    if !sent.status().is_success() {
        return Err("Slack didn't take the upload".into());
    }
    let mut done = json!({ "files": [{ "id": v["file_id"], "title": name }], "channel_id": channel });
    if !thread.is_empty() {
        done["thread_ts"] = json!(thread);
    }
    call(app, &s.bot_token, "files.completeUploadExternal", done).await.map(drop)
}

/// The user pressed a button on an approval card.
fn press(app: &Arc<App>, s: &Slack, p: &Value) {
    if p["type"] != "block_actions" || p["user"]["id"] != s.member.as_str() {
        return;
    }
    let Some((id, option)) = p["actions"][0]["value"].as_str().and_then(|v| v.split_once(':')) else { return };
    let (Ok(id), Ok(option)) = (id.parse::<i64>(), option.parse::<u64>()) else { return };
    let Some(m) = app.db.message(id) else { return };
    let q = m.question.clone().unwrap_or_default();
    let Some(label) = q["options"][option as usize].as_str().filter(|_| q["approval"] == true) else { return };
    let ok = app.answer_approval(&m, option, None);
    let result = if ok { format!("{}: {label}", q["tool"].as_str().unwrap_or("Action")) } else { "This card has expired.".into() };
    let body = json!({ "channel": p["container"]["channel_id"], "ts": p["container"]["message_ts"], "text": result, "blocks": [plain_block(&result)] });
    let (app, token) = (app.clone(), s.bot_token.clone());
    tokio::spawn(async move {
        if let Err(e) = call(&app, &token, "chat.update", body).await {
            eprintln!("Slack: {e}");
        }
    });
}

/// Plain, so nothing in a command can restyle the card.
fn plain_block(text: &str) -> Value {
    json!({ "type": "section", "text": { "type": "plain_text", "text": text, "emoji": false } })
}

fn target(via: &str) -> Option<(&str, &str)> {
    via.strip_prefix("slack:")?.split_once(':')
}

fn post(app: &Arc<App>, via: &str, mut body: Value) {
    let (Some((channel, thread)), Some(s)) = (target(via), config(app)) else { return };
    body["channel"] = json!(channel);
    if !thread.is_empty() {
        body["thread_ts"] = json!(thread);
    }
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = call(&app, &s.bot_token, "chat.postMessage", body).await {
            eprintln!("Slack: {e}");
        }
    });
}

/// Sends Markdown text to where a message came from.
pub fn tell(app: &Arc<App>, via: &str, text: &str) {
    const LIMIT: usize = 11_000; // Slack takes 12,000
    let cut = text.chars().count() > LIMIT;
    let text: String = text.chars().take(LIMIT).collect();
    let more = if cut { "\n\n(The rest is in SuperBot.)" } else { "" };
    post(app, via, json!({ "markdown_text": format!("{text}{more}") }));
}

/// The Bot's answer to a message from Slack.
pub fn reply(app: &Arc<App>, via: &str, messages: &[Message]) {
    let parts: Vec<String> = messages.iter().filter_map(bubble).collect();
    if !parts.is_empty() {
        tell(app, via, &parts.join("\n\n"));
    }
    let files: Vec<(String, Value)> = messages.iter().flat_map(|m| m.files.iter().map(|f| (m.bot_id.clone(), f.clone()))).collect();
    let (Some(s), false) = (config(app), files.is_empty()) else { return };
    let (app, via) = (app.clone(), via.to_string());
    tokio::spawn(async move {
        for (bot, f) in files {
            if let Err(e) = send_file(&app, &s, &via, &bot, &f).await {
                tell(&app, &via, &format!("I made {}, but couldn't send it here: {e}. It's in SuperBot.", f["name"].as_str().unwrap_or("a file")));
            }
        }
    });
}

fn bubble(m: &Message) -> Option<String> {
    let Some(q) = &m.question else { return Some(m.text.clone()).filter(|t| !t.is_empty()) };
    // Already sent while the Bot was waiting.
    if q["approval"] == true || q["handoff"] == true {
        return None;
    }
    if let Some(r) = q["routine"].as_object() {
        let get = |k: &str| r[k].as_str().unwrap_or("");
        return Some(format!("I suggest a routine: **{}** ({}). {}\n\nOpen SuperBot to add it.", get("name"), get("cron"), get("instruction")));
    }
    let options: Vec<String> = q["options"].as_array().into_iter().flatten().filter_map(|o| Some(format!("- {}", o.as_str()?))).collect();
    Some(format!("{}\n\n**{}**\n{}", m.text, q["title"].as_str().unwrap_or(""), options.join("\n")).trim().to_string())
}

/// An approval card with buttons. An action too long to show in full must be read in SuperBot.
pub fn card(app: &Arc<App>, via: &str, m: &Message) {
    let q = m.question.clone().unwrap_or_default();
    let get = |k: &str| q[k].as_str().unwrap_or("").to_string();
    let email = q["draft"].is_object();
    let title = if email { get("title") } else { format!("{} {}", get("title"), get("tool")) };
    let detail = if email { crate::draft::text(&q["draft"]) } else { get("detail") };
    if detail.chars().count() > 2500 {
        return tell(app, via, "I need your OK for something too long to show here. Open SuperBot to read it and answer.");
    }
    let buttons: Vec<Value> = q["options"].as_array().into_iter().flatten().filter_map(Value::as_str).enumerate()
        .map(|(i, o)| json!({ "type": "button", "action_id": format!("option{i}"), "value": format!("{}:{i}", m.id), "text": { "type": "plain_text", "text": o } }))
        .collect();
    let mut blocks = vec![plain_block(&title.chars().take(2900).collect::<String>())];
    if !detail.is_empty() {
        blocks.push(plain_block(&detail));
    }
    if email {
        blocks.push(plain_block("To change it first, open SuperBot."));
    }
    blocks.push(json!({ "type": "actions", "elements": buttons }));
    post(app, via, json!({ "text": "I need your OK.", "blocks": blocks }));
}

/// Slack's text format back to plain text: `<https://x|label>`, `<@U1>`, `&lt;`.
fn plain_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(len) = rest[i..].find('>') else {
            rest = &rest[i..];
            break;
        };
        let tag = &rest[i + 1..i + len];
        rest = &rest[i + len + 1..];
        match tag.split_once('|') {
            _ if tag.starts_with('@') => {}
            Some((link, _)) if link.starts_with("http") => out.push_str(link),
            Some((_, label)) => out.push_str(label),
            None => out.push_str(tag),
        }
    }
    out.push_str(rest);
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").trim().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn text() {
        use super::plain_text;
        assert_eq!(plain_text("<@U1> look at <https://a.example/?x=1&amp;y=2|this> in <#C1|general>"), "look at https://a.example/?x=1&y=2 in general");
        assert_eq!(plain_text("1 &lt; 2 &amp;lt;"), "1 < 2 &lt;");
        assert_eq!(plain_text("a <b"), "a <b");
    }
}
