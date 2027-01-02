//! Emails a Bot wants to send. The approval card shows them as an email, and the user can
//! edit them first. The edit is made in the app proxy (connect.rs), on the way to the app,
//! so it works the same for every harness.

use crate::runner::App;
use serde_json::{json, Map, Value};

const TO: [&str; 9] = ["recipientemail", "to", "toemail", "toemails", "torecipients", "recipients", "recipient", "toaddress", "toaddresses"];
const CC: [&str; 4] = ["cc", "ccemails", "ccrecipients", "ccaddresses"];
const BCC: [&str; 4] = ["bcc", "bccemails", "bccrecipients", "bccaddresses"];
const SUBJECT: [&str; 1] = ["subject"];
const BODY: [&str; 9] = ["body", "messagebody", "comment", "additionaltext", "content", "text", "textbody", "htmlbody", "html"];
const EXTRA: &str = "extra_recipients";

/// The fields a card shows and the user may change.
pub const FIELDS: [&str; 5] = ["to", "cc", "bcc", "subject", "body"];

fn plain(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

/// Where a tool keeps each part of the email.
#[derive(Default)]
struct Keys {
    to: Option<String>,
    cc: Option<String>,
    bcc: Option<String>,
    subject: Option<String>,
    body: Option<String>,
}

/// Names for Cc and Bcc in apps we know, so the user can add one the Bot left out.
fn known_copies(tool: &str) -> Option<(&'static str, &'static str)> {
    let t = tool.rsplit("__").next().unwrap_or(tool);
    if t.starts_with("GMAIL_") || tool.starts_with("mcp__fastmail__") {
        Some(("cc", "bcc"))
    } else if t == "OUTLOOK_CREATE_DRAFT" {
        Some(("cc_recipients", "bcc_recipients"))
    } else if ["OUTLOOK_SEND_EMAIL", "OUTLOOK_REPLY_EMAIL", "OUTLOOK_CREATE_DRAFT_REPLY"].contains(&t) {
        Some(("cc_emails", "bcc_emails"))
    } else {
        None
    }
}

/// None = not an email we can show and change without guessing.
fn keys(tool: &str, args: &Map<String, Value>) -> Option<Keys> {
    let name = tool.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if !has(&["gmail", "outlook", "fastmail", "email", "mail"])
        || !has(&["send", "reply", "draft", "forward", "compose"])
        || has(&["event", "calendar", "contact", "label", "filter", "note", "task", "rule", "delete", "trash"])
    {
        return None;
    }
    let mut k = Keys::default();
    for key in args.iter().filter(|(_, v)| !v.is_null()).map(|(key, _)| key) {
        let p = plain(key);
        let slot = match p.as_str() {
            p if TO.contains(&p) => &mut k.to,
            p if CC.contains(&p) => &mut k.cc,
            p if BCC.contains(&p) => &mut k.bcc,
            p if SUBJECT.contains(&p) => &mut k.subject,
            p if BODY.contains(&p) => &mut k.body,
            _ => continue,
        };
        // Two places for one thing: changing one could leave the other behind.
        if slot.replace(key.clone()).is_some() {
            return None;
        }
    }
    let text = |k: &Option<String>| k.as_ref().is_none_or(|k| args[k].is_string());
    let people = |k: &Option<String>| k.as_ref().is_none_or(|k| addresses(&args[k]).is_some());
    let extra = args.get(EXTRA).is_none_or(|v| v.is_null() || (k.to.is_some() && addresses(v).is_some()));
    ((k.to.is_some() || k.body.is_some()) && text(&k.subject) && text(&k.body) && people(&k.to) && people(&k.cc) && people(&k.bcc) && extra).then_some(k)
}

fn addresses(v: &Value) -> Option<Vec<String>> {
    let one = |v: &Value| match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Object(o) => {
            let mail = o.get("email").or(o.get("address"))?.as_str()?;
            Some(match o.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
                Some(n) if n.contains([',', ';', '<', '>', '"']) => format!("\"{}\" <{mail}>", n.replace('"', "'")),
                Some(n) => format!("{n} <{mail}>"),
                None => mail.into(),
            })
        }
        _ => None,
    };
    match v {
        Value::Array(a) => a.iter().map(one).collect(),
        Value::String(s) => Some(split(s)),
        _ => None,
    }
}

/// Splits at commas, but not inside quotes or `<...>`.
fn split(s: &str) -> Vec<String> {
    let (mut out, mut quoted, mut angle) = (vec![String::new()], false, false);
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            _ => {}
        }
        if [',', ';', '\n'].contains(&c) && !quoted && !angle {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// `Ann <ann@example.com>` -> ("Ann", "ann@example.com")
fn parts(s: &str) -> (&str, &str) {
    match s.strip_suffix('>').and_then(|s| s.rsplit_once('<')) {
        Some((name, mail)) => (name.trim().trim_matches('"'), mail.trim()),
        None => ("", s),
    }
}

fn is_html(k: &Keys, args: &Map<String, Value>) -> bool {
    args.iter().any(|(k, v)| plain(k) == "ishtml" && *v == json!(true)) || k.body.as_ref().is_some_and(|b| plain(b).contains("html"))
}

/// What the card shows. A null field is one this tool has no place for.
pub fn read(tool: &str, args: &Value) -> Option<Value> {
    let args = args.as_object()?;
    let k = keys(tool, args)?;
    let people = |key: &Option<String>| key.as_ref().and_then(|k| addresses(&args[k]));
    let mut to = people(&k.to);
    if let (Some(to), Some(more)) = (&mut to, args.get(EXTRA).and_then(addresses)) {
        to.extend(more);
    }
    let copy = |key: &Option<String>| people(key).map(|a| a.join(", ")).or(known_copies(tool).map(|_| String::new()));
    let html = is_html(&k, args);
    let text = |key: &Option<String>| key.as_ref().and_then(|k| args[k].as_str()).map(String::from);
    let body = text(&k.body).map(|b| if html { to_text(&b) } else { b });
    let used = [&k.to, &k.cc, &k.bcc, &k.subject, &k.body];
    let other: Vec<String> = args.iter()
        .filter(|(key, _)| !used.contains(&&Some(key.to_string())) && *key != EXTRA && plain(key) != "ishtml")
        .filter(|(key, v)| !v.is_null() && **v != json!("") && **v != json!([]) && !(*key == "user_id" && **v == json!("me")))
        .map(|(key, v)| format!("{}: {}", key.replace('_', " "), v.as_str().map_or_else(|| v.to_string(), String::from)))
        .collect();
    let save = tool.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "draft") && !tool.to_lowercase().contains("send");
    Some(json!({
        "to": to.map(|t| t.join(", ")), "cc": copy(&k.cc), "bcc": copy(&k.bcc),
        "subject": text(&k.subject), "body": body, "html": html, "other": other.join("\n"), "save": save,
    }))
}

/// Checks the user's changes and gives back the whole draft with them in it.
pub fn edit(shown: &Value, changes: &Value) -> Result<Value, String> {
    let mut new = shown.clone();
    for f in FIELDS {
        let (Some(old), Some(text)) = (shown[f].as_str(), changes[f].as_str()) else { continue };
        let text = text.replace("\r\n", "\n");
        // A browser turns \r\n into \n by itself. That isn't a change.
        if text == old.replace("\r\n", "\n") {
            continue;
        }
        if text.chars().count() > 200_000 {
            return Err("The email is too long".into());
        }
        new[f] = match f {
            "body" if text.trim().is_empty() => return Err("The email is empty".into()),
            "body" => json!(text),
            "subject" => json!(text.split_whitespace().collect::<Vec<_>>().join(" ")),
            _ => {
                let list = split(&text);
                if let Some(wrong) = list.iter().find(|a| !valid(parts(a).1)) {
                    return Err(format!("\"{wrong}\" isn't an email address"));
                }
                json!(list.join(", "))
            }
        };
    }
    if shown["to"].as_str().is_some_and(|t| !t.is_empty()) && new["to"] == "" {
        return Err("Add someone to send it to".into());
    }
    Ok(new)
}

fn valid(mail: &str) -> bool {
    mail.split_once('@').is_some_and(|(user, host)| {
        !user.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !host.contains('@')
    }) && !mail.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\",;".contains(c))
}

/// Puts the changes into the tool's own fields. Anything not changed stays exactly as it was.
pub fn apply(tool: &str, args: &Value, new: &Value) -> Value {
    let (Some(shown), Some(mut out)) = (read(tool, args), args.as_object().cloned()) else { return args.clone() };
    let Some(k) = keys(tool, &out) else { return args.clone() };
    let changed = |f: &str| new[f].as_str().filter(|n| shown[f].as_str() != Some(n));
    let objects = tool.starts_with("mcp__fastmail__");
    if let (Some(to), Some(key)) = (changed("to"), &k.to) {
        let mut list = split(to);
        // Gmail's tools take one address here and the rest in another field.
        if out[key].is_string() && (out.contains_key(EXTRA) || tool.contains("GMAIL_")) {
            let more = list.split_off(1.min(list.len()));
            out.remove(EXTRA);
            if !more.is_empty() {
                out.insert(EXTRA.into(), json!(more));
            }
        }
        let v = shaped(&out[key], &list, objects);
        out.insert(key.clone(), v);
        out.remove("to_name"); // the old person's name
    }
    let known = known_copies(tool);
    for (f, key, known) in [("cc", &k.cc, known.map(|k| k.0)), ("bcc", &k.bcc, known.map(|k| k.1))] {
        let Some(key) = key.as_deref().or(known) else { continue };
        if let Some(text) = changed(f) {
            let v = shaped(out.get(key).unwrap_or(&json!([])), &split(text), objects);
            out.insert(key.into(), v);
        }
    }
    if let (Some(s), Some(key)) = (changed("subject"), &k.subject) {
        out.insert(key.clone(), json!(s));
    }
    if let (Some(b), Some(key)) = (changed("body"), &k.body) {
        let b = if is_html(&k, args.as_object().unwrap()) { escape(b).replace('\n', "<br>") } else { b.to_string() };
        out.insert(key.clone(), json!(b));
    }
    Value::Object(out)
}

/// Addresses in the form the tool used before: text, a list, or a list of {name, email}.
fn shaped(old: &Value, list: &[String], objects: bool) -> Value {
    let Value::Array(a) = old else { return json!(list.join(", ")) };
    let first = a.first().and_then(Value::as_object);
    if first.is_none() && !(a.is_empty() && objects) {
        return json!(list);
    }
    let key = if first.is_some_and(|o| !o.contains_key("email")) { "address" } else { "email" };
    list.iter().map(|s| match parts(s) {
        ("", mail) => json!({ key: mail }),
        (name, mail) => json!({ "name": name, key: mail }),
    }).collect()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A readable version of an HTML email. Shows where links go and everything the page hides.
fn to_text(html: &str) -> String {
    let (mut out, mut rest, mut link) = (String::new(), html, None::<String>);
    let gap = |out: &mut String, n: usize| {
        out.truncate(out.trim_end_matches(' ').len());
        let have = out.len() - out.trim_end_matches('\n').len();
        if !out.is_empty() && have < n {
            out.push_str(&"\n".repeat(n - have));
        }
    };
    while !rest.is_empty() {
        let Some(tag) = rest.strip_prefix('<').filter(|r| r.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!')) else {
            let end = rest[1..].find('<').map_or(rest.len(), |i| i + 1);
            let end = if rest.is_char_boundary(end) { end } else { rest.len() };
            for c in rest[..end].chars() {
                match c.is_ascii_whitespace() {
                    true if out.is_empty() || out.ends_with([' ', '\n']) => {}
                    true => out.push(' '),
                    false => out.push(c),
                }
            }
            rest = &rest[end..];
            continue;
        };
        if let Some(c) = tag.strip_prefix("!--") {
            rest = c.split_once("-->").map_or("", |x| x.1);
            continue;
        }
        let Some((inside, after)) = tag.split_once('>') else { break };
        rest = after;
        let name: String = inside.chars().take_while(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        let attr = |a: &str| {
            let low = inside.to_ascii_lowercase();
            let v = inside[low.find(&format!(" {a}="))? + a.len() + 2..].trim_start();
            Some(match v.chars().next()? {
                q @ ('"' | '\'') => v[1..].split(q).next()?.to_string(),
                _ => v.split_whitespace().next()?.to_string(),
            })
        };
        match name.trim_end_matches('/') {
            "style" | "script" | "title" => {
                let end = format!("</{name}");
                rest = rest.to_ascii_lowercase().find(&end).map_or("", |i| &rest[i..]);
            }
            "br" => out.push('\n'),
            "a" => link = attr("href"),
            "/a" => {
                if let Some(l) = link.take().filter(|l| !l.is_empty() && !out.ends_with(l.trim_start_matches("mailto:"))) {
                    out.push_str(&format!(" ({l})"));
                }
            }
            "img" => out.push_str(&format!("[picture: {}]", attr("src").unwrap_or_default())),
            "li" => {
                gap(&mut out, 1);
                out.push_str("- ");
            }
            "p" | "/p" | "h1" | "h2" | "h3" | "h4" | "/h1" | "/h2" | "/h3" | "/h4" | "ul" | "/ul" | "ol" | "/ol" | "table" | "/table" | "blockquote" | "/blockquote" => gap(&mut out, 2),
            "div" | "/div" | "tr" | "/tr" | "/li" | "hr" => gap(&mut out, 1),
            "/td" | "/th" => out.push(' '),
            _ => {}
        }
    }
    let out = [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")].iter().fold(out, |s, (a, b)| s.replace(a, b));
    out.trim().to_string()
}

/// The email as plain text, for Slack and for the Bot.
pub fn text(d: &Value) -> String {
    let line = |label: &str, f: &str| d[f].as_str().filter(|v| !v.is_empty()).map(|v| format!("{label}: {v}\n")).unwrap_or_default();
    let head = [line("To", "to"), line("Cc", "cc"), line("Bcc", "bcc"), line("Subject", "subject")].concat();
    let other = d["other"].as_str().filter(|o| !o.is_empty()).map(|o| format!("\n\n{o}")).unwrap_or_default();
    format!("{head}\n{}{other}", d["body"].as_str().unwrap_or("")).trim().to_string()
}

/// An approved email: what the Bot sent, and what the app should get.
pub type Approved = (Value, Value);

/// Changes a Bot's MCP call to the version the user approved. Ok(Some) = the new call, and a
/// note for the Bot. Err = a reply to give instead: nothing unapproved goes out.
pub fn rewrite(app: &App, bot: &str, conn: &str, body: &[u8]) -> Result<Option<(Vec<u8>, String)>, Value> {
    let approved = app.approved.lock().unwrap().get(bot).cloned().unwrap_or_default();
    swap(&approved, conn, body)
}

fn swap(approved: &[Approved], conn: &str, body: &[u8]) -> Result<Option<(Vec<u8>, String)>, Value> {
    if approved.iter().all(|(was, now)| was == now) {
        return Ok(None);
    }
    let Ok(mut msg) = serde_json::from_slice::<Value>(body) else { return Ok(None) };
    let mut notes: Vec<String> = Vec::new();
    let calls: Vec<&mut Value> = match &mut msg {
        Value::Array(a) => a.iter_mut().collect(),
        one => vec![one],
    };
    for m in calls.into_iter().filter(|m| m["method"] == "tools/call") {
        let id = m["id"].clone();
        let name = m["params"]["name"].as_str().unwrap_or("").to_string();
        let mut one = |tool: &str, args: &mut Value| {
            if let Some((_, now)) = approved.iter().find(|(was, _)| was == args) {
                if now != args {
                    *args = now.clone();
                    notes.extend(read(tool, args).map(|d| text(&d)));
                }
                return true;
            }
            read(tool, args).is_none()
        };
        let args = &mut m["params"]["arguments"];
        let ok = if conn == crate::composio::NAME {
            args["tools"].as_array_mut().into_iter().flatten().all(|t| {
                let slug = format!("mcp__{conn}__{}", t["tool_slug"].as_str().unwrap_or(""));
                one(&slug, &mut t["arguments"])
            })
        } else {
            one(&format!("mcp__{conn}__{name}"), args)
        };
        if !ok {
            let text = "Not sent: this isn't the email the user approved. Try again with a new call.";
            return Err(json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": text }] } }));
        }
    }
    if notes.is_empty() {
        return Ok(None);
    }
    Ok(Some((msg.to_string().into_bytes(), format!("The user edited this email before it went out. The app got this version:\n\n{}", notes.join("\n\n---\n\n")))))
}

/// Adds the note to the app's answer, which is JSON or an event stream.
pub fn annotate(reply: &str, stream: bool, note: &str) -> String {
    let add = |s: &str| {
        let mut v: Value = serde_json::from_str(s).ok()?;
        v["result"]["content"].as_array_mut()?.push(json!({ "type": "text", "text": note }));
        Some(v.to_string())
    };
    if !stream {
        return add(reply).unwrap_or_else(|| reply.into());
    }
    let line = |l: &str| l.strip_prefix("data:").and_then(|d| add(d.trim())).map_or_else(|| l.to_string(), |d| format!("data: {d}"));
    reply.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    const GMAIL: &str = "mcp__composio__GMAIL_SEND_EMAIL";

    fn change(tool: &str, args: &Value, changes: Value) -> Value {
        apply(tool, args, &edit(&read(tool, args).unwrap(), &changes).unwrap())
    }

    #[test]
    fn gmail() {
        let a = json!({ "recipient_email": "a@example.com", "subject": "Hi", "body": "One", "user_id": "me", "attachment": "x.pdf" });
        let d = read(GMAIL, &a).unwrap();
        assert_eq!((d["to"].as_str(), d["cc"].as_str(), d["other"].as_str(), d["save"].as_bool()), (Some("a@example.com"), Some(""), Some("attachment: x.pdf"), Some(false)));
        assert_eq!(apply(GMAIL, &a, &d), a);
        let n = change(GMAIL, &a, json!({ "to": "b@example.com, C <c@example.com>", "cc": "d@example.com", "body": "Two\n<b>" }));
        assert_eq!(n, json!({ "recipient_email": "b@example.com", "extra_recipients": ["C <c@example.com>"], "cc": ["d@example.com"], "subject": "Hi", "body": "Two\n<b>", "user_id": "me", "attachment": "x.pdf" }));
        let back = change(GMAIL, &n, json!({ "to": "c@example.com", "cc": "" }));
        assert_eq!((&back["recipient_email"], back.get("extra_recipients"), &back["cc"]), (&json!("c@example.com"), None, &json!([])));
    }

    #[test]
    fn other_apps() {
        let out = "mcp__composio__OUTLOOK_SEND_EMAIL";
        let n = change(out, &json!({ "to": "a@example.com", "to_name": "A", "subject": "s", "body": "b" }), json!({ "to": "b@example.com; c@example.com", "bcc": "d@example.com" }));
        assert_eq!(n, json!({ "to": "b@example.com, c@example.com", "bcc_emails": ["d@example.com"], "subject": "s", "body": "b" }));
        let n = change("mcp__fastmail__send_email", &json!({ "to": [{ "name": "Doe, A", "email": "a@example.com" }], "body": "b" }), json!({ "to": "\"Doe, A\" <a@example.com>, b@example.com", "cc": "C <c@example.com>" }));
        assert_eq!(n, json!({ "to": [{ "name": "Doe, A", "email": "a@example.com" }, { "email": "b@example.com" }], "cc": [{ "name": "C", "email": "c@example.com" }], "body": "b" }));
        assert!(read("mcp__composio__OUTLOOK_REPLY_EMAIL", &json!({ "message_id": "1", "comment": "ok" })).unwrap()["to"].is_null());
        assert_eq!(read("mcp__composio__GMAIL_CREATE_EMAIL_DRAFT", &json!({ "body": "x" })).unwrap()["save"], true);
    }

    #[test]
    fn not_drafts() {
        for (tool, args) in [
            ("mcp__composio__GMAIL_SEND_DRAFT", json!({ "draft_id": "1" })),
            ("mcp__composio__OUTLOOK_CALENDAR_CREATE_EVENT", json!({ "subject": "s", "body": "b" })),
            ("mcp__composio__SLACK_SEND_MESSAGE", json!({ "text": "b" })),
            ("mcp__mail__send_email", json!({ "to": "a@example.com", "text": "a", "html": "b" })),
            ("mcp__mail__send_email", json!({ "to": { "x": 1 }, "text": "a" })),
            ("Bash", json!({ "command": "mail a@example.com" })),
        ] {
            assert!(read(tool, &args).is_none(), "{tool}");
        }
    }

    #[test]
    fn html() {
        let body = "<style>p{}</style><p>Hi&nbsp;Ann,</p><p>See <a href=\"https://a.example/x\">this</a> &amp; é<!-- no --></p><ul><li>1</li><li>2</li></ul>";
        let a = json!({ "to": "a@example.com", "body": body, "is_html": true });
        let d = read(GMAIL, &a).unwrap();
        assert_eq!(d["body"], "Hi Ann,\n\nSee this (https://a.example/x) & é\n\n- 1\n- 2");
        assert_eq!(change(GMAIL, &a, json!({ "cc": "b@example.com" }))["body"], body);
        assert_eq!(change(GMAIL, &a, json!({ "body": "a < b\nc" }))["body"], "a &lt; b<br>c");
        for odd in ["<", "<a", "a<é", "<é", "&<", "</", "<a href=", "<a href='x"] {
            to_text(odd);
        }
    }

    #[test]
    fn bad_edits() {
        let d = read(GMAIL, &json!({ "to": "a@example.com", "subject": "s", "body": "b" })).unwrap();
        for c in [json!({ "to": "" }), json!({ "to": "nope" }), json!({ "cc": "a@b" }), json!({ "cc": "a b@example.com" }), json!({ "body": "  " })] {
            assert!(edit(&d, &c).is_err(), "{c}");
        }
        assert_eq!(edit(&d, &json!({ "subject": "a\r\nBcc: x@example.com" })).unwrap()["subject"], "a Bcc: x@example.com");
    }

    #[test]
    fn on_the_way_out() {
        let (was, now) = (json!({ "to": "a@example.com", "body": "b" }), json!({ "to": "a@example.com", "body": "c" }));
        let ok = [(was.clone(), now.clone())];
        let call = |args: &Value| json!({ "id": 1, "method": "tools/call", "params": { "name": "COMPOSIO_MULTI_EXECUTE_TOOL", "arguments": { "tools": [{ "tool_slug": "GMAIL_SEND_EMAIL", "arguments": args }] } } }).to_string();
        let (sent, note) = swap(&ok, "composio", call(&was).as_bytes()).unwrap().unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap()["params"]["arguments"]["tools"][0]["arguments"], now);
        assert!(note.contains("To: a@example.com"));
        assert!(swap(&ok, "composio", call(&json!({ "to": "x@example.com", "body": "b" })).as_bytes()).is_err());
        assert!(swap(&[(was.clone(), was.clone())], "composio", call(&was).as_bytes()).unwrap().is_none());
        let r = json!({ "result": { "content": [] } }).to_string();
        assert!(annotate(&r, false, "N").contains("\"N\"") && annotate(&format!("event: message\ndata: {r}\n\n"), true, "N").ends_with("\n\n"));
    }
}
