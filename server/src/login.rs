//! Browser login: AUTH_PASSWORD in, a signed cookie out. The cookie is signed with the
//! password itself, so nothing on disk can forge one, and changing the password signs
//! everyone out.

use crate::connect::{mac_hex, same};
use axum::http::{header, HeaderMap};

const DAYS: i64 = 90;

pub struct Login {
    password: String,
    /// Failed tries wait in line here, so guessing is slow.
    slow: tokio::sync::Mutex<()>,
}

impl Login {
    pub fn new(password: String) -> Login {
        Login { password, slow: Default::default() }
    }

    pub fn off(&self) -> bool {
        self.password.is_empty()
    }

    pub async fn try_password(&self, given: &[u8]) -> bool {
        let ok = same(given, self.password.as_bytes());
        if !ok {
            let _turn = self.slow.lock().await;
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        ok
    }

    /// Differs per password, so two SuperBots on one host name don't share a cookie.
    fn cookie_name(&self) -> String {
        format!("superbot_{}", &mac_hex(&self.password, b"cookie name")[..8])
    }

    fn sign(&self, expires: i64) -> String {
        format!("{expires}.{}", mac_hex(&self.password, format!("session {expires}").as_bytes()))
    }

    pub fn cookie(&self, h: &HeaderMap, now_ms: i64) -> String {
        let https = h.get("x-forwarded-proto").is_some_and(|p| p == "https");
        let value = self.sign(now_ms / 1000 + DAYS * 86400);
        format!("{}={value}; Path=/; Max-Age={}; HttpOnly; SameSite=Lax{}", self.cookie_name(), DAYS * 86400, if https { "; Secure" } else { "" })
    }

    pub fn clear(&self) -> String {
        format!("{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax", self.cookie_name())
    }

    pub fn has_session(&self, h: &HeaderMap, now_ms: i64) -> bool {
        let name = self.cookie_name();
        h.get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|c| c.trim().split_once('='))
            .filter(|(n, _)| *n == name)
            .any(|(_, v)| {
                let expires = v.split('.').next().and_then(|e| e.parse::<i64>().ok()).unwrap_or(0);
                expires > now_ms / 1000 && same(v.as_bytes(), self.sign(expires).as_bytes())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions() {
        let l = Login::new("pw".into());
        let with = |c: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::COOKIE, format!("a=b; {}", c.split(';').next().unwrap()).parse().unwrap());
            h
        };
        let c = l.cookie(&HeaderMap::new(), 0);
        assert!(l.has_session(&with(&c), 1000));
        assert!(!l.has_session(&with(&c), (DAYS + 1) * 86_400_000));
        assert!(!Login::new("other".into()).has_session(&with(&c), 1000));
        assert!(!l.has_session(&with(&c.replace("=7776000.", "=9999999999.")), 1000));
        assert!(!l.has_session(&HeaderMap::new(), 0));
        assert!(!l.has_session(&with(&l.clear()), 0));
    }
}
