//! `botctl`: the CLI Bots use for routines, other Bots, and handing their screen to the user. Works with any harness,
//! because every harness can run a shell command. Talks to botd over local HTTP.
//! No dependencies: a tiny HTTP/1.0 client over a TCP socket.

use std::io::{Read, Write};
use std::net::TcpStream;

const HELP: &str = r#"botctl: manage your routines (scheduled tasks).

  botctl routines                                  List your routines
  botctl routine add "<name>" "<cron>" "<what to do>"
  botctl routine suggest "<name>" "<cron>" "<what to do>"
                                                   Show the user a card to add it. Use this for your own ideas
  botctl routine webhook "<name>" "<what to do>"   Start it from an outside service instead
  botctl routine email "<name>" "<from>" "<what to do>" ["<subject has>"]
                                                   Start it when an email arrives. The user approves it first.
  botctl routine run <id>                          Run it now, as a test
  botctl routine rm <id>                           Delete a routine
  botctl routine pause <id> | resume <id>
  botctl bots                                      List all Bots
  botctl ask "<Bot name or id>" "<message>"        Ask another Bot; prints its reply
  botctl send "<file>" ["<file>"...]               Give the user files; they appear in the chat
  botctl handoff "<what you need>"                 Ask the user to take over your screen; waits for "Done"

  botctl approve "<exactly what will happen>"      Ask the user's OK for something SuperBot can't check
  botctl secrets                                   List saved secrets (names only)
  botctl secret run NAME[,NAME2] -- <command>      Run a command with secrets in its environment

Cron has 5 fields in the server's local time: minute hour day month weekday.
  "30 7 * * *"    every day at 07:30
  "0 9 * * 1-5"   weekdays at 09:00
  "*/15 * * * *"  every 15 minutes
When a routine fires, you get "<what to do>" as a message and your reply goes to the user's chat.
If a routine only watches for something, say so in "<what to do>". When there is nothing to report, the user sees nothing.
Confirm the schedule with the user in plain words.

A webhook routine gets the event's data with the message. The user finds its address and key in your
details panel (click your name), under Routines.

An email routine gets each new email that matches: sender, date, subject, and text. <from> is an address
where * matches anything, like "*@school.org". Keep it as narrow as the job allows.

`ask`, `handoff`, `approve`, `routine email`, and `secret run` can take minutes: run them with a long command timeout (10 minutes).
If the other Bot takes longer, its reply arrives later as a new message."#;

fn api(method: &str, path: &str, body: Option<String>) -> Result<String, String> {
    let body = body.unwrap_or_default();
    call(method, path, body.len() as u64, body.as_bytes())
}

fn call(method: &str, path: &str, size: u64, mut body: impl Read) -> Result<String, String> {
    let (Ok(base), Ok(token)) = (std::env::var("BOT_API"), std::env::var("BOT_TOKEN")) else {
        return Err("botctl only works inside a Bot run (BOT_API and BOT_TOKEN are missing).".into());
    };
    let addr = base.trim_start_matches("http://").trim_end_matches('/');
    let mut s = TcpStream::connect(addr).map_err(|e| format!("Can't reach the server: {e}"))?;
    let req = format!(
        "{method} {path} HTTP/1.0\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {size}\r\n\r\n"
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    // If the server refuses early, its answer says why.
    let _ = std::io::copy(&mut body, &mut s);
    let mut res = String::new();
    s.read_to_string(&mut res).map_err(|e| e.to_string())?;
    let (head, body) = res.split_once("\r\n\r\n").unwrap_or((&res, ""));
    let code: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    if (200..300).contains(&code) {
        Ok(body.to_string())
    } else {
        // Pull "error" out of {"error":"..."} without a JSON library.
        let msg = body.split("\"error\":\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or(body);
        Err(format!("{msg} (HTTP {code})"))
    }
}

/// Sends the content, not the path: the server must not read files on a Bot's behalf.
fn upload(bot: &str, path: &str) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("Can't open {path}: {e}"))?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("{path} isn't a file. Zip a folder first."));
    }
    let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let name: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let out = call("POST", &format!("/api/bots/{bot}/files?name={name}"), meta.len(), f.take(meta.len()))?;
    out.split("\"id\":\"").nth(1).and_then(|r| r.split('"').next()).map(json_str).ok_or("Unexpected answer from the server".into())
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

fn run(args: &[String]) -> Result<String, String> {
    let bot = std::env::var("BOT_ID").unwrap_or_default();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["routines"] | ["routine", "list"] => api("GET", &format!("/api/bots/{bot}/routines"), None),
        ["routine", "add", name, cron, what] => {
            let body = format!("{{\"name\":{},\"cron\":{},\"instruction\":{}}}", json_str(name), json_str(cron), json_str(what));
            api("POST", &format!("/api/bots/{bot}/routines"), Some(body)).map(|_| format!("Added routine \"{name}\" ({cron})."))
        }
        ["routine", "suggest", name, cron, what] => {
            let body = format!("{{\"name\":{},\"cron\":{},\"instruction\":{}}}", json_str(name), json_str(cron), json_str(what));
            api("POST", "/api/suggest", Some(body)).map(|_| "The user has a card with Add and Dismiss. Don't add it yourself.".into())
        }
        ["routine", "webhook", name, what] => {
            let body = format!("{{\"name\":{},\"webhook\":true,\"instruction\":{}}}", json_str(name), json_str(what));
            api("POST", &format!("/api/bots/{bot}/routines"), Some(body))
                .map(|_| format!("Added webhook routine \"{name}\". Tell the user: click my name, then the link icon under Routines, for its address and key."))
        }
        ["routine", "email", name, from, what, subject @ ..] if subject.len() < 2 => {
            let subject = subject.first().copied().unwrap_or("");
            let body = format!("{{\"name\":{},\"mailFrom\":{},\"mailSubject\":{},\"instruction\":{}}}", json_str(name), json_str(from), json_str(subject), json_str(what));
            api("POST", &format!("/api/bots/{bot}/routines"), Some(body)).map(|_| format!("Added email routine \"{name}\". It checks for new mail every minute."))
        }
        ["routine", "run", id] => api("POST", &format!("/api/routines/{id}/run"), None).map(|_| "Started. It runs after your current task.".into()),
        ["routine", "rm" | "delete", id] => api("DELETE", &format!("/api/routines/{id}"), None).map(|_| "Deleted.".into()),
        ["routine", cmd @ ("pause" | "resume"), id] => {
            let body = format!("{{\"enabled\":{}}}", *cmd == "resume");
            api("PATCH", &format!("/api/routines/{id}"), Some(body)).map(|_| if *cmd == "pause" { "Paused." } else { "Resumed." }.into())
        }
        ["bots"] => api("GET", "/api/bots", None),
        ["ask", to, message] => {
            let body = format!("{{\"from\":{},\"to\":{},\"text\":{}}}", json_str(&bot), json_str(to), json_str(message));
            api("POST", "/api/ask", Some(body))
        }
        ["send", files @ ..] if !files.is_empty() => {
            let ids = files.iter().map(|f| upload(&bot, f)).collect::<Result<Vec<_>, _>>()?;
            api("POST", "/api/share", Some(format!("{{\"files\":[{}]}}", ids.join(",")))).map(|_| "Sent. The user sees it in the chat.".into())
        }
        ["handoff", text] => {
            let body = format!("{{\"from\":{},\"text\":{}}}", json_str(&bot), json_str(text));
            api("POST", "/api/handoff", Some(body))
        }
        // Called by the harness before each tool call, with the call as JSON on stdin.
        ["guard"] => {
            let mut call = String::new();
            std::io::stdin().read_to_string(&mut call).map_err(|e| e.to_string())?;
            api("POST", "/api/guard", Some(call)).map(|_| String::new())
        }
        ["approve", what] => api("POST", "/api/approve", Some(format!("{{\"text\":{}}}", json_str(what)))),
        ["secrets"] | ["secret", "list"] => api("GET", "/api/secrets", None),
        ["secret", "run", names, "--", cmd @ ..] if !cmd.is_empty() => {
            let list = |items: Vec<&str>| items.into_iter().map(json_str).collect::<Vec<_>>().join(",");
            let cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
            let body = format!("{{\"names\":[{}],\"cmd\":[{}],\"cwd\":{}}}", list(names.split(',').collect()), list(cmd.to_vec()), json_str(&cwd));
            api("POST", "/api/secrets/run", Some(body))
        }
        [] | ["help" | "--help" | "-h"] => Ok(HELP.into()),
        _ => Err("Unknown command. Run `botctl help`.".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) if out.is_empty() => {}
        Ok(out) => println!("{out}"),
        Err(e) => {
            // Exit code 2 is how harnesses are told to block a tool call.
            let guard = args.first().is_some_and(|a| a == "guard");
            eprintln!("{}{}", if guard { "" } else { "Error: " }, if guard { e.trim_end_matches(" (HTTP 403)") } else { &e });
            std::process::exit(if guard { 2 } else { 1 });
        }
    }
}
