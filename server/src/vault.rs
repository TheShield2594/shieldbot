//! The Vault: secrets the user saves for their Bots. Encrypted in SQLite with VAULT_KEY.
//! Bots never get a value: they ask the server to run a command that has it, and the
//! value is blanked out of the output.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};

pub struct Vault(XChaCha20Poly1305);

impl Vault {
    /// None when VAULT_KEY isn't set: the Vault is off.
    pub fn new(key: &str) -> Option<Vault> {
        (!key.is_empty()).then(|| Vault(XChaCha20Poly1305::new(&Key::from(<[u8; 32]>::from(Sha256::digest(key.as_bytes()))))))
    }

    /// `name` is bound in, so one secret's data can't be swapped for another's.
    pub fn seal(&self, name: &str, value: &str) -> Vec<u8> {
        let nonce: [u8; 24] = crate::random_bytes(24).try_into().unwrap();
        let data = self.0.encrypt(&XNonce::from(nonce), Payload { msg: value.as_bytes(), aad: name.as_bytes() }).expect("encrypt");
        [nonce.to_vec(), data].concat()
    }

    pub fn open(&self, name: &str, sealed: &[u8]) -> Option<String> {
        let nonce: [u8; 24] = sealed.get(..24)?.try_into().ok()?;
        let data = self.0.decrypt(&XNonce::from(nonce), Payload { msg: &sealed[24..], aad: name.as_bytes() }).ok()?;
        String::from_utf8(data).ok()
    }
}

/// Secret names double as environment variables: GITHUB_TOKEN.
pub fn valid_name(n: &str) -> bool {
    const TAKEN: [&str; 6] = ["PATH", "HOME", "SHELL", "USER", "DISPLAY", "IFS"];
    n.len() <= 60
        && n.starts_with(|c: char| c.is_ascii_uppercase())
        && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !TAKEN.contains(&n)
        && !n.starts_with("BOT_")
        && !n.starts_with("LD_")
}

/// Runs `cmd` with the secrets in its environment. Returns its output, values hidden.
pub async fn run(cmd: &[String], cwd: &std::path::Path, env: std::collections::HashMap<String, String>, secrets: &[(String, String)], limit: std::time::Duration) -> String {
    use std::process::Stdio;
    let child = tokio::process::Command::new(&cmd[0])
        .args(&cmd[1..])
        .current_dir(cwd)
        .envs(env)
        .envs(secrets.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn();
    let child = match child {
        Ok(c) => c,
        Err(e) => return format!("Couldn't start {}: {e}", cmd[0]),
    };
    let pid = child.id();
    let Ok(done) = tokio::time::timeout(limit, child.wait_with_output()).await else {
        if let Some(pid) = pid {
            crate::adapters::kill_group(pid, "KILL");
        }
        return "Stopped: it took too long.".into();
    };
    let Ok(out) = done else { return "Couldn't read its output.".into() };
    let mut text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    for (name, value) in secrets {
        text = hide(&text, name, value);
    }
    let mut text: String = text.chars().take(100_000).collect();
    if !out.status.success() {
        text.push_str(&format!("\n({})", out.status));
    }
    text
}

fn hide(text: &str, name: &str, value: &str) -> String {
    // Line by line too: a key file may be printed in pieces.
    let lines = value.lines().map(str::trim).filter(|l| l.len() >= 6);
    let mut parts: Vec<&str> = std::iter::once(value.trim()).chain(lines).filter(|p| !p.is_empty()).collect();
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    parts.iter().fold(text.to_string(), |t, p| t.replace(p, &format!("[{name}]")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let v = Vault::new("k1").unwrap();
        let s = v.seal("A", "hunter22");
        assert_eq!(v.open("A", &s).as_deref(), Some("hunter22"));
        assert_eq!(v.open("B", &s), None);
        assert_eq!(Vault::new("k2").unwrap().open("A", &s), None);
        assert!(!s.windows(8).any(|w| w == b"hunter22"));
        assert!(Vault::new("").is_none());
    }

    #[test]
    fn hides_values() {
        assert_eq!(hide("x hunter22 y", "PW", "hunter22"), "x [PW] y");
        assert_eq!(hide("got: line-two", "K", "line-one\nline-two"), "got: [K]");
        assert!(valid_name("GITHUB_TOKEN") && !valid_name("PATH") && !valid_name("a b") && !valid_name("LD_PRELOAD"));
    }
}
