//! SQLite storage: Bots, messages, routines. One connection behind a mutex;
//! every call is short.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use crate::approvals::Rule;
use crate::connect::AppConn;
use crate::push::Device;
use serde_json::Value;
use std::sync::Mutex;

#[derive(Clone, Serialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub color: String,
    pub shape: String,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(skip)]
    pub session_id: Option<String>,
    pub primary: bool,
    pub hidden: bool,
    pub unread: bool,
    /// "auto", "strict", or "off". See approvals.rs.
    pub approvals: String,
    pub created_at: i64,
}

#[derive(Clone, Serialize)]
pub struct Message {
    pub id: i64,
    #[serde(rename = "botId")]
    pub bot_id: String,
    /// "user", "bot", or "routine"
    pub role: String,
    pub text: String,
    /// { title, options, picked? }
    pub question: Option<Value>,
    /// Attached files: { id, name, size, kind }. See files.rs.
    pub files: Vec<Value>,
    pub error: bool,
    /// "queued" | "running" | "done" for user and routine messages
    #[serde(skip)]
    pub status: Option<String>,
    /// For "peer" and "reply" messages: the other Bot's id.
    #[serde(rename = "fromBot")]
    pub from_bot: Option<String>,
    /// Where it came from and the answer goes, if not the web app. See slack.rs. "app" = a routine someone ran by hand.
    #[serde(skip)]
    pub via: Option<String>,
    #[serde(rename = "at")]
    pub created_at: i64,
}

#[derive(Clone, Serialize)]
pub struct Routine {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    /// Empty for a webhook or email routine.
    pub cron: String,
    /// Set for a webhook routine. Only the user sees it.
    #[serde(skip)]
    pub hook_key: Option<String>,
    pub webhook: bool,
    /// Set for an email routine: the sender's address, `*` for anything.
    pub mail_from: Option<String>,
    /// Text the subject must contain.
    pub mail_subject: Option<String>,
    pub instruction: String,
    pub enabled: bool,
    pub last_run_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Default)]
pub struct BotPatch {
    pub name: Option<String>,
    pub color: Option<String>,
    pub shape: Option<String>,
    pub harness: Option<String>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    pub session_id: Option<Option<String>>,
    pub hidden: Option<bool>,
    pub unread: Option<bool>,
    pub approvals: Option<String>,
}

pub struct Db(Mutex<Connection>);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn bot_row(r: &Row) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: r.get("id")?,
        name: r.get("name")?,
        color: r.get("color")?,
        shape: r.get("shape")?,
        harness: r.get("harness")?,
        model: r.get("model")?,
        effort: r.get("effort")?,
        session_id: r.get("session_id")?,
        primary: r.get("primary_bot")?,
        hidden: r.get("hidden")?,
        unread: r.get("unread")?,
        approvals: r.get("approvals")?,
        created_at: r.get("created_at")?,
    })
}

fn message_row(r: &Row) -> rusqlite::Result<Message> {
    let q: Option<String> = r.get("question")?;
    let files: Option<String> = r.get("files")?;
    Ok(Message {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        role: r.get("role")?,
        text: r.get("text")?,
        question: q.and_then(|s| serde_json::from_str(&s).ok()),
        files: files.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        error: r.get("error")?,
        status: r.get("status")?,
        from_bot: r.get("from_bot")?,
        via: r.get("via")?,
        created_at: r.get("created_at")?,
    })
}

fn routine_row(r: &Row) -> rusqlite::Result<Routine> {
    Ok(Routine {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        name: r.get("name")?,
        cron: r.get("cron")?,
        webhook: r.get::<_, Option<String>>("hook_key")?.is_some(),
        hook_key: r.get("hook_key")?,
        mail_from: r.get("mail_from")?,
        mail_subject: r.get("mail_subject")?,
        instruction: r.get("instruction")?,
        enabled: r.get("enabled")?,
        last_run_at: r.get("last_run_at")?,
        created_at: r.get("created_at")?,
    })
}

/// Message search. Triggers keep it up to date.
fn add_search(c: &Connection) -> rusqlite::Result<()> {
    if c.query_row("SELECT 1 FROM sqlite_master WHERE name = 'messages_search'", [], |_| Ok(())).optional()?.is_some() {
        return Ok(());
    }
    // What the chat shows: the text, a question's title, and file names.
    let body = |m: &str| {
        format!(
            "{m}.text || CASE WHEN json_extract({m}.question, '$.approval') THEN '' ELSE coalesce(char(10) || json_extract({m}.question, '$.title'), '') END
             || coalesce((SELECT char(10) || group_concat(json_extract(value, '$.name'), char(10)) FROM json_each({m}.files)), '')"
        )
    };
    c.execute_batch(&format!(
        "BEGIN;
        CREATE VIRTUAL TABLE messages_search USING fts5(body, tokenize = 'unicode61 remove_diacritics 2');
        CREATE TRIGGER messages_search_add AFTER INSERT ON messages BEGIN
          INSERT INTO messages_search (rowid, body) VALUES (new.id, {});
        END;
        CREATE TRIGGER messages_search_delete AFTER DELETE ON messages BEGIN
          DELETE FROM messages_search WHERE rowid = old.id;
        END;
        INSERT INTO messages_search (rowid, body) SELECT id, {} FROM messages;
        COMMIT;",
        body("new"),
        body("messages")
    ))
}

/// A consistent copy of a database that may be in use.
pub fn copy(from: &std::path::Path, to: &std::path::Path) -> rusqlite::Result<()> {
    let c = Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    c.busy_timeout(std::time::Duration::from_secs(30))?;
    c.execute("VACUUM INTO ?", [to.to_string_lossy()]).map(drop)
}

/// Checks a restored database and makes it safe to start: work that was waiting back then
/// must not run now. Says what's in it.
pub fn check_copy(path: &std::path::Path) -> Result<String, String> {
    let bad = |e: rusqlite::Error| format!("The database in this backup is damaged: {e}");
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(bad)?;
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).map_err(bad)?;
    if ok != "ok" {
        return Err(format!("The database in this backup is damaged: {ok}"));
    }
    c.execute("UPDATE messages SET status = 'done' WHERE status IN ('queued', 'running')", []).map_err(bad)?;
    let count = |t: &str, one: &str| c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).map(|n| format!("{n} {one}{}", if n == 1 { "" } else { "s" })).map_err(bad);
    Ok(format!("{} and {}", count("bots", "Bot")?, count("messages", "message")?))
}

impl Db {
    pub fn open(path: &std::path::Path) -> rusqlite::Result<Db> {
        let c = Connection::open(path)?;
        c.execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS bots (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              color TEXT NOT NULL,
              shape TEXT NOT NULL,
              harness TEXT NOT NULL,
              model TEXT,
              session_id TEXT,
              primary_bot INTEGER NOT NULL DEFAULT 0,
              hidden INTEGER NOT NULL DEFAULT 0,
              unread INTEGER NOT NULL DEFAULT 0,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              role TEXT NOT NULL,
              text TEXT NOT NULL,
              question TEXT,
              error INTEGER NOT NULL DEFAULT 0,
              status TEXT,
              created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS messages_bot ON messages(bot_id, id);
            CREATE TABLE IF NOT EXISTS routines (
              id TEXT PRIMARY KEY,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              name TEXT NOT NULL,
              cron TEXT NOT NULL,
              instruction TEXT NOT NULL,
              enabled INTEGER NOT NULL DEFAULT 1,
              last_run_at INTEGER,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS rules (id TEXT PRIMARY KEY, kind TEXT NOT NULL, pattern TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS secrets (name TEXT PRIMARY KEY, note TEXT NOT NULL, data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS apps (name TEXT PRIMARY KEY, url TEXT NOT NULL, secret TEXT);
            CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS devices (endpoint TEXT PRIMARY KEY, key BLOB NOT NULL, auth BLOB NOT NULL, origin TEXT NOT NULL);",
        )?;
        // Added after the first release; fails harmlessly if it already exists.
        let _ = c.execute("ALTER TABLE messages ADD COLUMN from_bot TEXT", []);
        let _ = c.execute("ALTER TABLE bots ADD COLUMN effort TEXT", []);
        let _ = c.execute("ALTER TABLE bots ADD COLUMN approvals TEXT NOT NULL DEFAULT 'auto'", []);
        let _ = c.execute("ALTER TABLE routines ADD COLUMN hook_key TEXT", []);
        let _ = c.execute("ALTER TABLE routines ADD COLUMN mail_from TEXT", []);
        let _ = c.execute("ALTER TABLE routines ADD COLUMN mail_subject TEXT", []);
        let _ = c.execute("ALTER TABLE messages ADD COLUMN via TEXT", []);
        let _ = c.execute("ALTER TABLE messages ADD COLUMN files TEXT", []);
        add_search(&c)?;
        Ok(Db(Mutex::new(c)))
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    // Bots

    pub fn bots(&self) -> Vec<Bot> {
        let c = self.c();
        let mut s = c.prepare("SELECT * FROM bots ORDER BY primary_bot DESC, created_at").unwrap();
        s.query_map([], bot_row).unwrap().filter_map(Result::ok).collect()
    }

    pub fn bot(&self, id: &str) -> Option<Bot> {
        self.c().query_row("SELECT * FROM bots WHERE id = ?", [id], bot_row).optional().ok().flatten()
    }

    pub fn create_bot(&self, name: &str, color: &str, shape: &str, harness: &str, model: Option<&str>, primary: bool) -> Bot {
        let id = crate::short_id();
        self.c()
            .execute(
                "INSERT INTO bots (id, name, color, shape, harness, model, primary_bot, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![id, name, color, shape, harness, model, primary, now()],
            )
            .unwrap();
        self.bot(&id).unwrap()
    }

    pub fn update_bot(&self, id: &str, p: BotPatch) {
        let c = self.c();
        let set = |col: &str, v: &dyn rusqlite::ToSql| {
            c.execute(&format!("UPDATE bots SET {col} = ? WHERE id = ?"), params![v, id]).unwrap();
        };
        if let Some(v) = p.name { set("name", &v) }
        if let Some(v) = p.color { set("color", &v) }
        if let Some(v) = p.shape { set("shape", &v) }
        if let Some(v) = p.harness { set("harness", &v) }
        if let Some(v) = p.model { set("model", &v) }
        if let Some(v) = p.effort { set("effort", &v) }
        if let Some(v) = p.session_id { set("session_id", &v) }
        if let Some(v) = p.hidden { set("hidden", &v) }
        if let Some(v) = p.unread { set("unread", &v) }
        if let Some(v) = p.approvals { set("approvals", &v) }
    }

    pub fn delete_bot(&self, id: &str) {
        self.c().execute("DELETE FROM bots WHERE id = ?", [id]).unwrap();
    }

    // Messages

    /// The newest messages before `before`, oldest first.
    pub fn messages(&self, bot_id: &str, before: i64, limit: i64) -> Vec<Message> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM (SELECT * FROM messages WHERE bot_id = ? AND id < ? ORDER BY id DESC LIMIT ?) ORDER BY id")
            .unwrap();
        s.query_map(params![bot_id, before, limit], message_row).unwrap().filter_map(Result::ok).collect()
    }

    pub fn messages_after(&self, bot_id: &str, after: i64, limit: i64) -> Vec<Message> {
        let c = self.c();
        let mut s = c.prepare("SELECT * FROM messages WHERE bot_id = ? AND id > ? ORDER BY id LIMIT ?").unwrap();
        s.query_map(params![bot_id, after, limit], message_row).unwrap().filter_map(Result::ok).collect()
    }

    /// Messages with all these words, newest first. The last word may be unfinished.
    pub fn search(&self, text: &str, bot_id: Option<&str>) -> Vec<Value> {
        let words: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(|w| format!("\"{w}\"")).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let c = self.c();
        let mut s = c
            .prepare(
                "SELECT m.id, m.bot_id, m.role, m.created_at, snippet(messages_search, 0, char(1), char(2), '…', 14)
                 FROM messages_search JOIN messages m ON m.id = messages_search.rowid
                 WHERE messages_search MATCH ?1 AND (?2 IS NULL OR m.bot_id = ?2) ORDER BY m.id DESC LIMIT 50",
            )
            .unwrap();
        let row = |r: &Row| Ok(serde_json::json!({ "id": r.get::<_, i64>(0)?, "botId": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?, "at": r.get::<_, i64>(3)?, "text": r.get::<_, String>(4)? }));
        s.query_map(params![words.join(" ") + "*", bot_id], row).unwrap().filter_map(Result::ok).collect()
    }

    /// Ids of all files in messages.
    pub fn file_ids(&self) -> std::collections::HashSet<String> {
        let c = self.c();
        let mut s = c.prepare("SELECT files FROM messages WHERE files IS NOT NULL").unwrap();
        let lists = s.query_map([], |r| r.get::<_, String>(0)).unwrap().filter_map(Result::ok);
        lists.filter_map(|l| serde_json::from_str::<Vec<Value>>(&l).ok()).flatten().filter_map(|f| f["id"].as_str().map(String::from)).collect()
    }

    pub fn last_message(&self, bot_id: &str) -> Option<Message> {
        self.c()
            .query_row(
                "SELECT * FROM messages WHERE bot_id = ? AND role != 'routine' ORDER BY id DESC LIMIT 1",
                [bot_id],
                message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn message(&self, id: i64) -> Option<Message> {
        self.c().query_row("SELECT * FROM messages WHERE id = ?", [id], message_row).optional().ok().flatten()
    }

    pub fn add_message(&self, bot_id: &str, role: &str, text: &str, question: Option<&Value>, error: bool, status: Option<&str>) -> Message {
        self.add_message_from(bot_id, role, text, question, error, status, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_message_from(&self, bot_id: &str, role: &str, text: &str, question: Option<&Value>, error: bool, status: Option<&str>, from_bot: Option<&str>) -> Message {
        self.insert(bot_id, role, text, question, error, status, from_bot, &[])
    }

    pub fn add_message_files(&self, bot_id: &str, role: &str, text: &str, status: Option<&str>, files: &[Value]) -> Message {
        self.insert(bot_id, role, text, None, false, status, None, files)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(&self, bot_id: &str, role: &str, text: &str, question: Option<&Value>, error: bool, status: Option<&str>, from_bot: Option<&str>, files: &[Value]) -> Message {
        let files = (!files.is_empty()).then(|| Value::from(files.to_vec()).to_string());
        let c = self.c();
        c.execute(
            "INSERT INTO messages (bot_id, role, text, question, error, status, from_bot, files, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![bot_id, role, text, question.map(|q| q.to_string()), error, status, from_bot, files, now()],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        drop(c);
        self.message(id).unwrap()
    }

    pub fn last_id(&self) -> i64 {
        self.c().query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get(0)).unwrap_or(0)
    }

    /// The Bot's chat bubbles written after message `after`.
    pub fn replies_after(&self, bot_id: &str, after: i64) -> Vec<Message> {
        let c = self.c();
        let mut s = c.prepare("SELECT * FROM messages WHERE bot_id = ? AND id > ? AND role = 'bot' ORDER BY id").unwrap();
        s.query_map(params![bot_id, after], message_row).unwrap().filter_map(Result::ok).collect()
    }

    pub fn delete_message(&self, id: i64) {
        self.c().execute("DELETE FROM messages WHERE id = ?", [id]).unwrap();
    }

    /// Names of routines this Bot suggested and the user turned down, newest first.
    pub fn turned_down(&self, bot_id: &str) -> Vec<String> {
        let c = self.c();
        let mut s = c.prepare("SELECT json_extract(question, '$.routine.name') FROM messages WHERE bot_id = ? AND question LIKE '%\"routine\":{%' AND json_extract(question, '$.picked') = 1 ORDER BY id DESC LIMIT 20").unwrap();
        s.query_map([bot_id], |r| r.get(0)).unwrap().filter_map(Result::ok).collect()
    }

    pub fn set_status(&self, id: i64, status: &str) {
        self.c().execute("UPDATE messages SET status = ? WHERE id = ?", params![status, id]).unwrap();
    }

    pub fn set_via(&self, id: i64, via: &str) {
        self.c().execute("UPDATE messages SET via = ? WHERE id = ?", params![via, id]).unwrap();
    }

    pub fn set_question(&self, id: i64, q: &Value) {
        self.c().execute("UPDATE messages SET question = ? WHERE id = ?", params![q.to_string(), id]).unwrap();
    }

    pub fn pending(&self) -> Vec<Message> {
        let c = self.c();
        let mut s = c.prepare("SELECT * FROM messages WHERE status IN ('queued', 'running') ORDER BY id").unwrap();
        s.query_map([], message_row).unwrap().filter_map(Result::ok).collect()
    }

    // Routines

    pub fn routines(&self, bot_id: Option<&str>) -> Vec<Routine> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM routines WHERE ?1 IS NULL OR bot_id = ?1 ORDER BY created_at")
            .unwrap();
        s.query_map([bot_id], routine_row).unwrap().filter_map(Result::ok).collect()
    }

    pub fn routine(&self, id: &str) -> Option<Routine> {
        self.c().query_row("SELECT * FROM routines WHERE id = ?", [id], routine_row).optional().ok().flatten()
    }

    pub fn add_routine(&self, bot_id: &str, name: &str, cron: &str, instruction: &str, hook_key: Option<&str>) -> Routine {
        let id = crate::short_id();
        self.c()
            .execute(
                "INSERT INTO routines (id, bot_id, name, cron, instruction, hook_key, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![id, bot_id, name, cron, instruction, hook_key, now()],
            )
            .unwrap();
        self.routine(&id).unwrap()
    }

    pub fn add_mail_routine(&self, bot_id: &str, name: &str, instruction: &str, from: &str, subject: &str) -> Routine {
        let r = self.add_routine(bot_id, name, "", instruction, None);
        self.c().execute("UPDATE routines SET mail_from = ?, mail_subject = ? WHERE id = ?", [from, subject, &r.id]).unwrap();
        self.routine(&r.id).unwrap()
    }

    pub fn update_routine(&self, id: &str, name: Option<&str>, cron: Option<&str>, instruction: Option<&str>, enabled: Option<bool>) {
        let c = self.c();
        let set = |col: &str, v: &dyn rusqlite::ToSql| {
            c.execute(&format!("UPDATE routines SET {col} = ? WHERE id = ?"), params![v, id]).unwrap();
        };
        if let Some(v) = name { set("name", &v) }
        if let Some(v) = cron { set("cron", &v) }
        if let Some(v) = instruction { set("instruction", &v) }
        if let Some(v) = enabled { set("enabled", &v) }
    }

    pub fn routine_ran(&self, id: &str, at: i64) {
        self.c().execute("UPDATE routines SET last_run_at = ? WHERE id = ?", params![at, id]).unwrap();
    }

    pub fn delete_routine(&self, id: &str) {
        self.c().execute("DELETE FROM routines WHERE id = ?", [id]).unwrap();
    }

    /// Approval cards nobody answered before a restart.
    pub fn open_approvals(&self) -> Vec<Message> {
        let c = self.c();
        let mut s = c.prepare("SELECT * FROM messages WHERE question LIKE '%\"approval\":true%'").unwrap();
        let all = s.query_map([], message_row).unwrap().filter_map(Result::ok);
        all.filter(|m| m.question.as_ref().is_some_and(|q| q["picked"].is_null())).collect()
    }

    // Approval rules

    pub fn rules(&self) -> Vec<Rule> {
        let c = self.c();
        let mut s = c.prepare("SELECT id, kind, pattern FROM rules ORDER BY kind, rowid").unwrap();
        s.query_map([], |r| Ok(Rule { id: r.get(0)?, kind: r.get(1)?, pattern: r.get(2)? })).unwrap().filter_map(Result::ok).collect()
    }

    pub fn add_rule(&self, kind: &str, pattern: &str) {
        self.c().execute("INSERT INTO rules (id, kind, pattern) VALUES (?, ?, ?)", [&crate::short_id(), kind, pattern]).unwrap();
    }

    pub fn delete_rule(&self, id: &str) {
        self.c().execute("DELETE FROM rules WHERE id = ?", [id]).unwrap();
    }

    // Vault: values are sealed by vault.rs before they get here

    /// Names and notes only.
    pub fn secrets(&self) -> Vec<(String, String)> {
        let c = self.c();
        let mut s = c.prepare("SELECT name, note FROM secrets ORDER BY name").unwrap();
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().filter_map(Result::ok).collect()
    }

    pub fn secret(&self, name: &str) -> Option<Vec<u8>> {
        self.c().query_row("SELECT data FROM secrets WHERE name = ?", [name], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_secret(&self, name: &str, note: &str, data: &[u8]) {
        self.c().execute("INSERT OR REPLACE INTO secrets (name, note, data) VALUES (?, ?, ?)", params![name, note, data]).unwrap();
    }

    pub fn delete_secret(&self, name: &str) {
        self.c().execute("DELETE FROM secrets WHERE name = ?", [name]).unwrap();
    }

    // Small server-wide values

    pub fn value(&self, key: &str) -> Option<String> {
        self.c().query_row("SELECT value FROM kv WHERE key = ?", [key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_value(&self, key: &str, value: &str) {
        self.c().execute("INSERT OR REPLACE INTO kv (key, value) VALUES (?, ?)", [key, value]).unwrap();
    }

    pub fn delete_value(&self, key: &str) {
        self.c().execute("DELETE FROM kv WHERE key = ?", [key]).unwrap();
    }

    // Devices that get notifications

    pub fn devices(&self) -> Vec<Device> {
        let c = self.c();
        let mut s = c.prepare("SELECT endpoint, key, auth, origin FROM devices").unwrap();
        s.query_map([], |r| Ok(Device { endpoint: r.get(0)?, key: r.get(1)?, auth: r.get(2)?, origin: r.get(3)? })).unwrap().filter_map(Result::ok).collect()
    }

    pub fn add_device(&self, d: &Device) {
        self.c()
            .execute("INSERT OR REPLACE INTO devices (endpoint, key, auth, origin) VALUES (?, ?, ?, ?)", params![d.endpoint, d.key, d.auth, d.origin])
            .unwrap();
    }

    pub fn delete_device(&self, endpoint: &str) {
        self.c().execute("DELETE FROM devices WHERE endpoint = ?", [endpoint]).unwrap();
    }

    // Apps

    pub fn apps(&self) -> Vec<AppConn> {
        let c = self.c();
        let mut s = c.prepare("SELECT name, url, secret, EXISTS (SELECT 1 FROM kv WHERE key = 'oauth:' || name) FROM apps ORDER BY name").unwrap();
        s.query_map([], |r| Ok(AppConn { name: r.get(0)?, url: r.get(1)?, secret: r.get(2)?, signed_in: r.get(3)? })).unwrap().filter_map(Result::ok).collect()
    }

    pub fn app(&self, name: &str) -> Option<AppConn> {
        self.apps().into_iter().find(|a| a.name == name)
    }

    pub fn set_app(&self, a: &AppConn) {
        self.c().execute("INSERT OR REPLACE INTO apps (name, url, secret) VALUES (?, ?, ?)", params![a.name, a.url, a.secret]).unwrap();
    }

    pub fn delete_app(&self, name: &str) {
        self.c().execute("DELETE FROM apps WHERE name = ?", [name]).unwrap();
    }
}
