//! Backups: one .tar.gz with the chats, Bot memory, files, and sessions. `botd backup` and
//! `botd restore` run it by hand, BACKUP_DIR once a day, and Settings as a download.
//! Agent logins and VAULT_KEY are left out.

use crate::runner::App;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const MANIFEST: &str = "superbot.json";
const STAGE: &str = ".restoring";
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone)]
pub struct Places {
    pub data: PathBuf,
    pub workspace: PathBuf,
    pub home: PathBuf,
    /// Where daily backups go. None = off.
    pub daily: Option<PathBuf>,
}

impl Places {
    /// Folders in an archive, and where they belong.
    fn roots(&self) -> [(&'static str, &Path); 3] {
        [("data", &self.data), ("workspace", &self.workspace), ("home", &self.home)]
    }

    fn skip(&self, top: &Path, path: &Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if self.daily.as_deref() == Some(path) || ["node_modules", "__pycache__", ".cache", STAGE].contains(&&*name) {
            return true;
        }
        let first = path.parent() == Some(top);
        if first && (name.starts_with("replaced-") || name == "lost+found") {
            return true;
        }
        // Live database files (a clean copy goes in instead), sockets, and the browsers' caches and locks.
        top == self.data
            && (first && (name.starts_with("app.sqlite") || name.starts_with(".snapshot-") || [".lock", "screens"].contains(&&*name))
                || name.starts_with("Singleton")
                || ["Cache", "Code Cache", "GPUCache", "ShaderCache", "GrShaderCache", "CacheStorage"].contains(&&*name))
    }

    /// Everything to save, as (name in the archive, path).
    fn list(&self) -> Vec<(PathBuf, PathBuf)> {
        fn walk(p: &Places, top: &Path, dir: &Path, name: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
            for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
                let path = e.path();
                if p.skip(top, &path) {
                    continue;
                }
                let name = name.join(e.file_name());
                out.push((name.clone(), path.clone()));
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(p, top, &path, &name, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, &self.data, &self.data, Path::new("data"), &mut out);
        walk(self, &self.workspace, &self.workspace, Path::new("workspace"), &mut out);
        for s in crate::adapters::SESSIONS {
            walk(self, &self.home, &self.home.join(s), &Path::new("home").join(s), &mut out);
        }
        out
    }
}

/// Holds DATA_DIR for this process, so a restore can't run under a live server.
pub fn lock(data: &Path) -> Result<fs::File, String> {
    let f = fs::File::create(data.join(".lock")).map_err(|e| format!("Can't write to {}: {e}", data.display()))?;
    match f.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err("SuperBot is running on this DATA_DIR. Stop it first.".into()),
        _ => Ok(f), // some network drives have no locks
    }
}

/// Exactly `left` bytes, even if the file changes meanwhile. Anything else would break the archive.
struct Exact<R> {
    file: R,
    left: u64,
}

impl<R: Read> Read for Exact<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = buf.len().min(self.left.min(1 << 20) as usize);
        let mut n = self.file.read(&mut buf[..want])?;
        if n == 0 {
            buf[..want].fill(0);
            n = want;
        }
        self.left -= n as u64;
        Ok(n)
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Writes a backup. Works while the server runs. Returns the files it couldn't read.
pub fn write(p: &Places, out: impl Write) -> Result<Vec<PathBuf>, String> {
    let err = |e: io::Error| format!("Can't write the backup: {e}");
    let mut tar = tar::Builder::new(GzEncoder::new(out, Compression::fast()));
    tar.follow_symlinks(false);
    let mut put = |name: &str, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o600);
        tar.append_data(&mut h, name, data)
    };
    put(MANIFEST, json!({ "format": 1, "at": crate::db::now() }).to_string().as_bytes()).map_err(err)?;

    let snapshot = Temp(p.data.join(format!(".snapshot-{}", crate::short_id())));
    crate::db::copy(&p.data.join("app.sqlite"), &snapshot.0).map_err(|e| format!("Can't copy the database: {e}"))?;
    let mut skipped = Vec::new();
    let all = std::iter::once((PathBuf::from("data/app.sqlite"), snapshot.0.clone())).chain(p.list());
    for (name, path) in all {
        let Ok(meta) = fs::symlink_metadata(&path) else { continue }; // gone since
        let mut h = tar::Header::new_gnu();
        h.set_metadata(&meta);
        if meta.is_symlink() {
            h.set_size(0);
            if let Ok(to) = fs::read_link(&path) {
                tar.append_link(&mut h, &name, to).map_err(err)?;
            }
        } else if meta.is_dir() {
            h.set_size(0);
            tar.append_data(&mut h, &name, io::empty()).map_err(err)?;
        } else if meta.is_file() {
            match fs::File::open(&path) {
                Ok(f) => {
                    h.set_size(meta.len());
                    tar.append_data(&mut h, &name, Exact { file: f, left: meta.len() }).map_err(err)?;
                }
                Err(_) => skipped.push(path),
            }
        }
    }
    tar.into_inner().and_then(|gz| gz.finish()).and_then(|mut out| out.flush()).map_err(err)?;
    Ok(skipped)
}

fn unpack(p: &Places, input: impl Read) -> Result<Value, String> {
    let broken = |e: io::Error| format!("This isn't a complete SuperBot backup: {e}");
    let mut gz = GzDecoder::new(input);
    let mut manifest = Value::Null;
    let mut tar = tar::Archive::new(&mut gz);
    for entry in tar.entries().map_err(broken)? {
        let mut e = entry.map_err(broken)?;
        let name = e.path().map_err(broken)?.into_owned();
        if name == Path::new(MANIFEST) {
            let mut text = String::new();
            e.by_ref().take(10_000).read_to_string(&mut text).map_err(broken)?;
            manifest = serde_json::from_str(&text).unwrap_or_default();
            if manifest["format"] != 1 {
                return Err("This backup needs a newer SuperBot.".into());
            }
            continue;
        }
        if manifest.is_null() {
            return Err("This isn't a SuperBot backup.".into());
        }
        let stage = match name.components().next() {
            Some(Component::Normal(n)) if n == "workspace" => p.workspace.join(STAGE),
            Some(Component::Normal(n)) if n == "data" || n == "home" => p.data.join(STAGE),
            _ => continue,
        };
        // unpack_in refuses paths and links that lead out of the folder.
        e.unpack_in(&stage).map_err(|e| format!("Can't unpack {}. The backup is damaged, or the disk is full. ({e})", name.display()))?;
        if e.header().entry_type().is_dir() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(stage.join(&name), fs::Permissions::from_mode(0o755)); // so its files can follow
        }
    }
    // Reads to the end, which also checks the checksum.
    io::copy(&mut gz, &mut io::sink()).map_err(broken)?;
    if manifest.is_null() {
        return Err("This isn't a SuperBot backup.".into());
    }
    Ok(manifest)
}

/// Moves what `top` holds now into a folder next to it, and the restored files in. Returns that folder.
fn swap(p: &Places, top: &Path, from: &Path) -> Result<Option<PathBuf>, String> {
    let err = |e: io::Error| format!("Can't move files in {}: {e}", top.display());
    let old = top.join(format!("replaced-{}", chrono::Local::now().format("%Y-%m-%d-%H%M%S")));
    for e in fs::read_dir(top).map_err(err)?.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        if [STAGE, ".lock", "lost+found"].contains(&&*name) || name.starts_with("replaced-") || p.daily.as_deref() == Some(&e.path()) {
            continue;
        }
        fs::create_dir_all(&old).map_err(err)?;
        fs::rename(e.path(), old.join(e.file_name())).map_err(err)?;
    }
    for e in fs::read_dir(from).into_iter().flatten().filter_map(Result::ok) {
        fs::rename(e.path(), top.join(e.file_name())).map_err(err)?;
    }
    Ok(old.exists().then_some(old))
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.filter_map(Result::ok) {
        let to = to.join(e.file_name());
        match e.file_type()? {
            t if t.is_dir() => copy_tree(&e.path(), &to)?,
            t if t.is_file() => drop(fs::copy(e.path(), to)?),
            _ => {}
        }
    }
    Ok(())
}

/// Puts a backup in place. Unpacks and checks all of it first, so a bad file changes nothing.
pub fn restore(p: &Places, input: impl Read, vault: Option<&crate::vault::Vault>) -> Result<String, String> {
    for (_, top) in p.roots() {
        fs::create_dir_all(top).map_err(|e| format!("Can't create {}: {e}", top.display()))?;
    }
    let _lock = lock(&p.data)?;
    let stages = [p.data.join(STAGE), p.workspace.join(STAGE)];
    let clear = || for s in &stages { let _ = fs::remove_dir_all(s); };
    clear();
    for s in &stages {
        fs::create_dir_all(s).map_err(|e| format!("Can't create {}: {e}", s.display()))?;
    }
    let staged = unpack(p, input).and_then(|m| Ok((m, crate::db::check_copy(&stages[0].join("data/app.sqlite"))?)));
    let (manifest, summary) = staged.inspect_err(|_| clear())?;

    let old = [swap(p, &p.data, &stages[0].join("data"))?, swap(p, &p.workspace, &stages[1].join("workspace"))?];
    let sessions = stages[0].join("home");
    if sessions.exists() && let Err(e) = copy_tree(&sessions, &p.home) {
        eprintln!("Couldn't restore the agents' sessions: {e}. The Bots still have their chats and memory.");
    }
    clear();

    let at = manifest["at"].as_i64().and_then(chrono::DateTime::from_timestamp_millis).unwrap_or_default().with_timezone(&chrono::Local);
    let mut text = format!("Restored {summary} from {}.", at.format("%Y-%m-%d %H:%M"));
    for o in old.iter().flatten() {
        text.push_str(&format!("\nWhat was there before is in {}. Delete it when all is well.", o.display()));
    }
    let db = crate::db::Db::open(&p.data.join("app.sqlite")).map_err(|e| e.to_string())?;
    if let Some((name, _)) = db.secrets().first() {
        let opens = vault.zip(db.secret(name)).is_some_and(|(v, data)| v.open(name, &data).is_some());
        if !opens {
            text.push_str("\nThe saved secrets can't be read with this VAULT_KEY. Put the old one in .env, or save the secrets again.");
        }
    }
    text.push_str("\nStart SuperBot now. Agents need a new login on a new server.");
    Ok(text)
}

/// `botd backup [file]` and `botd restore <file>`, where `-` is a pipe.
pub fn command(args: &[String], p: &Places, vault: Option<&crate::vault::Vault>) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["backup", file @ ..] if file.len() < 2 => {
            let skipped = match file.first() {
                Some(&"-") => write(p, io::BufWriter::new(io::stdout().lock()))?,
                f => {
                    let f = f.map_or_else(|| PathBuf::from(file_name()), PathBuf::from);
                    let skipped = write_file(p, &f)?;
                    eprintln!("Saved {}.", f.display());
                    skipped
                }
            };
            for s in &skipped {
                eprintln!("Not in the backup, no permission to read it: {}", s.display());
            }
            eprintln!("Keep a copy of VAULT_KEY too. It isn't in the backup.");
            Ok(())
        }
        ["restore", "-"] => restore(p, io::stdin().lock(), vault).map(|t| println!("{t}")),
        ["restore", file] => {
            let f = fs::File::open(file).map_err(|e| format!("Can't open {file}: {e}"))?;
            restore(p, io::BufReader::new(f), vault).map(|t| println!("{t}"))
        }
        _ => Err("Use: botd backup [file], or botd restore <file>. - stands for a pipe.".into()),
    }
}

pub fn file_name() -> String {
    chrono::Local::now().format("superbot-%Y-%m-%d-%H%M.tar.gz").to_string()
}

/// Only the owner can read it. It appears under its name once it's complete.
fn write_file(p: &Places, to: &Path) -> Result<Vec<PathBuf>, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let part = Temp(to.with_extension("part"));
    let f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part.0).map_err(|e| format!("Can't write to {}: {e}", part.0.display()))?;
    let skipped = write(p, io::BufWriter::new(&f))?;
    f.sync_all().and_then(|_| fs::rename(&part.0, to)).map_err(|e| e.to_string())?;
    Ok(skipped)
}

// Daily

fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    #[allow(clippy::unnecessary_cast)] // narrower on some systems
    (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

/// Our own daily backups, oldest first.
fn saved(dir: &Path) -> Vec<PathBuf> {
    let ours = |n: &str| n.strip_prefix("superbot-").and_then(|n| n.strip_suffix(".tar.gz")).is_some_and(|d| d.len() == 15 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
    let mut all: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).filter(|e| ours(&e.file_name().to_string_lossy())).map(|e| e.path()).collect();
    all.sort();
    all
}

/// Makes a backup if the newest is a day old. Returns whether it did.
fn daily(p: &Places, dir: &Path, keep: usize) -> Result<bool, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Can't write to {}: {e}", dir.display()))?;
    let newest = saved(dir).last().and_then(|f| fs::metadata(f).and_then(|m| m.modified()).ok());
    if newest.is_some_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < DAY) {
        return Ok(false);
    }
    let need: u64 = p.list().iter().filter_map(|(_, path)| fs::symlink_metadata(path).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
    if free_bytes(dir).is_some_and(|free| free < need + (1 << 30)) {
        return Err(format!("Not enough free space in {}", dir.display()));
    }
    write_file(p, &dir.join(file_name()))?;
    let all = saved(dir);
    for f in &all[..all.len().saturating_sub(keep.max(1))] {
        let _ = fs::remove_file(f);
    }
    Ok(true)
}

pub fn status(app: &App) -> Value {
    let last: Value = app.db.value("backup").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    json!({ "daily": app.places.daily.is_some(), "at": last["at"], "error": last["error"] })
}

/// Once an hour: the daily backup, and uploads nobody sent.
pub fn start(app: Arc<App>, keep: usize) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || {
                crate::files::tidy(&a);
                let Some(dir) = &a.places.daily else { return };
                let before = status(&a);
                match daily(&a.places, dir, keep) {
                    Ok(true) => a.db.set_value("backup", &json!({ "at": crate::db::now() }).to_string()),
                    Ok(false) => {}
                    Err(e) => {
                        eprintln!("Backup: {e}");
                        a.db.set_value("backup", &json!({ "at": before["at"], "error": e }).to_string());
                        // Say it once, not every hour.
                        if before["error"].is_null() && let Some(b) = a.db.bots().into_iter().find(|b| b.primary) {
                            a.say(&b.id, &format!("The daily backup didn't work: {e}. See Settings, Backup."), true);
                            crate::push::notify(&a, &b.id, "The daily backup didn't work.");
                        }
                    }
                }
            })
            .await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// Hands each piece to the browser. Stops when it hangs up.
struct Pipe(tokio::sync::mpsc::Sender<io::Result<Vec<u8>>>);

impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.blocking_send(Ok(b.to_vec())).map_err(|_| io::Error::other("the download stopped"))?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A backup as a download, made while it is sent.
pub fn download(app: Arc<App>) -> axum::body::Body {
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    tokio::task::spawn_blocking(move || {
        match write(&app.places, io::BufWriter::with_capacity(256 << 10, Pipe(tx.clone()))) {
            Ok(skipped) => {
                for s in skipped {
                    eprintln!("Backup: no permission to read {}", s.display());
                }
                app.db.set_value("backup", &json!({ "at": crate::db::now(), "error": status(&app)["error"] }).to_string());
            }
            // Breaks the download off, so half a backup can't pass for a whole one.
            Err(e) => {
                eprintln!("Backup: {e}");
                let _ = tx.blocking_send(Err(io::Error::other(e)));
            }
        }
    });
    axum::body::Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(name: &str) -> Places {
        let base = std::env::temp_dir().join(format!("sb-{name}-{}", crate::short_id()));
        let p = Places { data: base.join("d"), workspace: base.join("w"), home: base.join("h"), daily: None };
        for (_, d) in p.roots() {
            fs::create_dir_all(d).unwrap();
        }
        p
    }

    #[test]
    fn there_and_back() {
        let a = places("a");
        let db = crate::db::Db::open(&a.data.join("app.sqlite")).unwrap();
        let bot = db.create_bot("Ada", "#fff", "gear", "claude", None, true);
        db.add_message(&bot.id, "user", "remember me", None, false, Some("queued"));
        fs::write(a.workspace.join("plan.txt"), "v1").unwrap();
        std::os::unix::fs::symlink("plan.txt", a.workspace.join("link")).unwrap();
        fs::create_dir_all(a.workspace.join("x/node_modules")).unwrap();
        let session = a.home.join(crate::adapters::SESSIONS[0]);
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("s.jsonl"), "s").unwrap();
        fs::write(a.home.join("login.json"), "secret").unwrap();
        let mut file = Vec::new();
        write(&a, &mut file).unwrap();

        let b = places("b");
        fs::write(b.workspace.join("plan.txt"), "other").unwrap();
        // Broken or foreign files change nothing.
        assert!(restore(&b, &file[..file.len() - 9], None).is_err());
        assert!(restore(&b, &b"hello"[..], None).is_err());
        assert_eq!(fs::read_to_string(b.workspace.join("plan.txt")).unwrap(), "other");
        assert!(!b.data.join("app.sqlite").exists() && !b.workspace.join(STAGE).exists());

        let busy = lock(&b.data).unwrap();
        assert!(restore(&b, &file[..], None).unwrap_err().contains("Stop it first"));
        drop(busy);

        let said = restore(&b, &file[..], None).unwrap();
        assert!(said.contains("1 Bot and 1 message"), "{said}");
        assert_eq!(fs::read_to_string(b.workspace.join("link")).unwrap(), "v1");
        assert!(!b.workspace.join("x/node_modules").exists() && !b.home.join("login.json").exists());
        assert!(b.home.join(crate::adapters::SESSIONS[0]).join("s.jsonl").exists());
        let old = fs::read_dir(&b.workspace).unwrap().filter_map(Result::ok).find(|e| e.file_name().to_string_lossy().starts_with("replaced-")).unwrap();
        assert_eq!(fs::read_to_string(old.path().join("plan.txt")).unwrap(), "other");
        let db = crate::db::Db::open(&b.data.join("app.sqlite")).unwrap();
        assert_eq!(db.search("remem", None).len(), 1);
        assert!(db.pending().is_empty(), "old work must not run again");
    }

    #[test]
    fn keeps_a_few() {
        let p = places("c");
        crate::db::Db::open(&p.data.join("app.sqlite")).unwrap();
        let dir = p.data.join("backups");
        fs::create_dir_all(&dir).unwrap();
        for f in ["superbot-2026-01-01-0000.tar.gz", "superbot-2026-01-02-0000.tar.gz", "superbot-mine.tar.gz"] {
            let f = fs::File::create(dir.join(f)).unwrap();
            f.set_modified(SystemTime::now() - 2 * DAY).unwrap();
        }
        assert_eq!(daily(&p, &dir, 2), Ok(true));
        assert_eq!(daily(&p, &dir, 2), Ok(false));
        let left: Vec<_> = saved(&dir);
        assert!(left.len() == 2 && left[0].ends_with("superbot-2026-01-02-0000.tar.gz"));
        assert!(dir.join("superbot-mine.tar.gz").exists());
    }
}
