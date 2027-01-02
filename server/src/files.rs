//! Files in chat, both ways. Each is kept as DATA_DIR/files/<bot>/<id>/<name>, so the
//! chat still has it when a Bot changes or deletes its own copy.

use crate::runner::App;
use futures_util::{Stream, StreamExt};
use serde_json::{json, Value};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

pub const MAX_BYTES: u64 = 250 << 20;
pub const MAX_PER_MESSAGE: usize = 20;

pub fn dir(app: &App) -> PathBuf {
    app.cfg.data_dir.join("files")
}

/// A name that is safe on disk, in a command, and in a header.
fn clean(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let ok: String = base.chars().map(|c| if c.is_control() || "\"'`$<>|&;*?\u{202e}".contains(c) { '_' } else { c }).collect();
    let ok = ok.trim().trim_start_matches(['.', '-']);
    // 255 bytes is the limit for a file name. Keep the ending.
    let (stem, ext) = ok.rsplit_once('.').filter(|(s, e)| !s.is_empty() && e.len() <= 12).map_or((ok, String::new()), |(s, e)| (s, format!(".{e}")));
    let mut short = String::new();
    for c in stem.chars().take_while({
        let mut n = 0;
        move |c| { n += c.len_utf8(); n <= 180 }
    }) {
        short.push(c);
    }
    if short.is_empty() { format!("file{ext}") } else { short + &ext }
}

/// (Content type, how the web app shows it). Unknown types are only offered as a download.
fn kind(name: &str) -> (&'static str, &'static str) {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    match ext.as_str() {
        "png" => ("image/png", "image"),
        "jpg" | "jpeg" => ("image/jpeg", "image"),
        "gif" => ("image/gif", "image"),
        "webp" => ("image/webp", "image"),
        "avif" => ("image/avif", "image"),
        "svg" => ("image/svg+xml", "image"),
        "mp4" | "m4v" => ("video/mp4", "video"),
        "mov" => ("video/quicktime", "video"),
        "webm" => ("video/webm", "video"),
        "mp3" => ("audio/mpeg", "audio"),
        "m4a" => ("audio/mp4", "audio"),
        "wav" => ("audio/wav", "audio"),
        "ogg" => ("audio/ogg", "audio"),
        "pdf" => ("application/pdf", "pdf"),
        "html" | "htm" => ("text/html; charset=utf-8", "html"),
        "txt" | "md" | "csv" | "tsv" | "json" | "yaml" | "yml" | "toml" | "xml" | "log" | "ics" | "js" | "ts" | "css" | "py" | "rs" | "sh" | "sql" => {
            ("text/plain; charset=utf-8", "text")
        }
        _ => ("application/octet-stream", ""),
    }
}

/// Files come from Bots and from strangers' emails, so none may act as the web app.
/// `sandbox` gives a page its own empty origin: no cookies, no access to SuperBot.
fn policy(kind: &str) -> Option<&'static str> {
    match kind {
        "html" => Some("sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' https:; style-src 'unsafe-inline' https:; img-src https: data: blob:; font-src https: data:; media-src https: data: blob:"),
        "pdf" => None, // browsers can't show a sandboxed PDF
        _ => Some("sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:"),
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A saved file: its path, and what the web app and messages hold about it.
pub fn find(app: &App, bot_id: &str, id: &str) -> Option<(PathBuf, Value)> {
    if !valid_id(id) || app.db.bot(bot_id).is_none() {
        return None;
    }
    let entry = std::fs::read_dir(dir(app).join(bot_id).join(id)).ok()?.filter_map(Result::ok).next()?;
    let meta = entry.metadata().ok().filter(|m| m.is_file())?;
    let name = entry.file_name().to_string_lossy().into_owned();
    Some((entry.path(), json!({ "id": id, "name": name, "size": meta.len(), "kind": kind(&name).1 })))
}

/// Saves a file as it arrives. Leaves nothing behind if that fails.
pub async fn save<B: AsRef<[u8]>, E>(app: &App, bot_id: &str, name: &str, mut data: impl Stream<Item = Result<B, E>> + Unpin) -> Result<Value, String> {
    let id: String = crate::random_bytes(12).iter().map(|x| format!("{x:02x}")).collect();
    let folder = dir(app).join(bot_id).join(&id);
    let path = folder.join(clean(name));
    let write = async {
        let disk = |e: std::io::Error| format!("Can't save the file: {e}");
        tokio::fs::create_dir_all(&folder).await.map_err(disk)?;
        let mut f = tokio::fs::File::create(&path).await.map_err(disk)?;
        let mut size = 0;
        while let Some(part) = data.next().await {
            let part = part.map_err(|_| "The upload was cut off")?;
            size += part.as_ref().len() as u64;
            if size > MAX_BYTES {
                return Err(format!("Files can be up to {} MB", MAX_BYTES >> 20));
            }
            f.write_all(part.as_ref()).await.map_err(disk)?;
        }
        f.flush().await.map_err(disk)?;
        // Read-only: a Bot works on a copy.
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o444)).await.map_err(disk)
    };
    let cleanup = Cleanup(Some(folder.clone())); // also runs if the browser hangs up
    write.await?;
    cleanup.keep();
    find(app, bot_id, &id).map(|f| f.1).ok_or_else(|| "Can't save the file".into())
}

struct Cleanup(Option<PathBuf>);

impl Cleanup {
    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// The files named in a request, checked.
pub fn pick(app: &App, bot_id: &str, ids: &Value) -> Result<Vec<Value>, String> {
    let ids: Vec<&str> = ids.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if ids.len() > MAX_PER_MESSAGE {
        return Err(format!("Send up to {MAX_PER_MESSAGE} files at a time"));
    }
    ids.iter().map(|id| find(app, bot_id, id).map(|f| f.1).ok_or_else(|| "A file is missing. Attach it again.".into())).collect()
}

/// What the Bot reads: any harness can open a path.
pub fn prompt(app: &App, bot_id: &str, files: &[Value]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let line = |f: &Value| match find(app, bot_id, f["id"].as_str().unwrap_or("")) {
        Some((path, f)) => format!("- {} ({} bytes)", path.display(), f["size"]),
        None => format!("- {} (no longer there)", f["name"].as_str().unwrap_or("A file")),
    };
    format!("[Attached files. Open them before you answer.]\n{}", files.iter().map(line).collect::<Vec<_>>().join("\n"))
}

pub fn names(files: &[Value]) -> String {
    files.iter().filter_map(|f| f["name"].as_str()).collect::<Vec<_>>().join(", ")
}

/// Uploads nobody sent, a day later.
pub fn tidy(app: &App) {
    let used = app.db.file_ids();
    let old = SystemTime::now() - Duration::from_secs(24 * 3600);
    let list = |p: PathBuf| std::fs::read_dir(p).into_iter().flatten().filter_map(Result::ok);
    for f in list(dir(app)).flat_map(|b| list(b.path())) {
        let id = f.file_name().to_string_lossy().into_owned();
        if valid_id(&id) && !used.contains(&id) && f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < old) {
            let _ = std::fs::remove_dir_all(f.path());
        }
    }
}

/// "bytes=5-9", "bytes=5-", or "bytes=-5" as a start and a length. Safari plays video only this way.
fn range(h: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = h.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => (size.saturating_sub(n.parse().ok()?), size.checked_sub(1)?),
        (a, "") => (a.parse().ok()?, size.checked_sub(1)?),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(size.checked_sub(1)?)),
    };
    (start <= end && start < size).then(|| (start, end - start + 1))
}

pub async fn serve(path: PathBuf, info: &Value, range_header: Option<&str>, download: bool) -> Result<axum::response::Response, String> {
    use axum::http::header::*;
    let name = info["name"].as_str().unwrap_or("file");
    let (mime, kind) = kind(name);
    let mut f = tokio::fs::File::open(path).await.map_err(|e| e.to_string())?;
    let size = f.metadata().await.map_err(|e| e.to_string())?.len();
    let part = range_header.and_then(|h| range(h, size));
    let (start, len) = part.unwrap_or((0, size));
    f.seek(SeekFrom::Start(start)).await.map_err(|e| e.to_string())?;
    let body = futures_util::stream::unfold(f.take(len), |mut f| async move {
        let mut buf = Vec::with_capacity(64 << 10);
        match f.read_buf(&mut buf).await {
            Ok(0) => None,
            Ok(_) => Some((Ok(buf), f)),
            Err(e) => Some((Err(e), f)),
        }
    });
    let encoded: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let how = if download || kind.is_empty() { "attachment" } else { "inline" };
    let mut res = axum::http::Response::builder()
        .status(if part.is_some() { 206 } else { 200 })
        .header(CONTENT_TYPE, mime)
        .header(CONTENT_LENGTH, len)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_DISPOSITION, format!("{how}; filename*=UTF-8''{encoded}"))
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(CACHE_CONTROL, "private, max-age=31536000, immutable");
    if let Some(p) = policy(kind) {
        res = res.header(CONTENT_SECURITY_POLICY, p);
    }
    if part.is_some() {
        res = res.header(CONTENT_RANGE, format!("bytes {start}-{}/{size}", start + len - 1));
    }
    res.body(axum::body::Body::from_stream(body)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe() {
        assert_eq!(clean("../../etc/passwd"), "passwd");
        assert_eq!(clean("C:\\x\\Tax 2026.pdf"), "Tax 2026.pdf");
        assert_eq!(clean("..hidden"), "hidden");
        assert_eq!(clean("a\n$(rm).txt"), "a__(rm).txt");
        assert_eq!(clean(""), "file");
        assert_eq!(clean("..."), "file");
        let long = clean(&format!("{}.pdf", "é".repeat(400)));
        assert!(long.len() < 200 && long.ends_with(".pdf"));
    }

    #[test]
    fn ranges() {
        assert_eq!(range("bytes=0-1", 10), Some((0, 2)));
        assert_eq!(range("bytes=5-", 10), Some((5, 5)));
        assert_eq!(range("bytes=-3", 10), Some((7, 3)));
        assert_eq!(range("bytes=5-99", 10), Some((5, 5)));
        for bad in ["bytes=10-", "bytes=5-2", "bytes=0-1,4-5", "x", "bytes=-0"] {
            assert_eq!(range(bad, 10), None, "{bad}");
        }
        assert_eq!(range("bytes=0-", 0), None);
    }
}
