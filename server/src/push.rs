//! Notifications on the user's devices, for when the app isn't open. Browsers get Web Push,
//! encrypted for the device. The iPhone app gets Apple's push (APNs), which Apple can read.

use crate::db::now;
use crate::runner::App;
use base64ct::{Base64UrlUnpadded as B64, Encoding};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::pkcs8::DecodePrivateKey;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Device {
    pub endpoint: String,
    /// The device's public key and shared secret. Empty for the iPhone app.
    pub key: Vec<u8>,
    pub auth: [u8; 16],
    /// Where the user opens SuperBot. Push services want a contact address.
    pub origin: String,
}

impl Device {
    /// From the browser's `PushSubscription.toJSON()`, or `{apns, sandbox}` from the iPhone app.
    pub fn from_json(v: &Value) -> Option<Device> {
        if let Some(token) = v["apns"].as_str() {
            let ok = (32..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit());
            let host = if v["sandbox"] == true { "api.sandbox.push.apple.com" } else { "api.push.apple.com" };
            return ok.then(|| Device { endpoint: format!("https://{host}/3/device/{token}"), key: vec![], auth: [0; 16], origin: String::new() });
        }
        let text = |v: &Value| v.as_str().map(|s| s.trim_end_matches('=').to_string());
        let endpoint = v["endpoint"].as_str().filter(|e| e.starts_with("https://") && e.len() < 2000)?.to_string();
        let key = B64::decode_vec(&text(&v["keys"]["p256dh"])?).ok()?;
        p256::PublicKey::from_sec1_bytes(&key).ok()?;
        let auth = B64::decode_vec(&text(&v["keys"]["auth"])?).ok()?.try_into().ok()?;
        let origin = v["origin"].as_str().filter(|o| o.starts_with("https://") || o.starts_with("http://"))?.to_string();
        Some(Device { endpoint, key, auth, origin })
    }
}

/// Apple's push service: a key from the user's Apple Developer account.
pub struct Apple {
    key: SigningKey,
    key_id: String,
    team_id: String,
    /// The app's bundle ID.
    topic: String,
    /// Apple rejects tokens that are over an hour old, or renewed too often.
    token: Mutex<(i64, String)>,
}

impl Apple {
    /// Off when `key` is empty.
    pub fn new(key: &str, key_id: String, team_id: String, topic: String) -> Result<Option<Apple>, &'static str> {
        if key.is_empty() {
            return Ok(None);
        }
        if key_id.is_empty() || team_id.is_empty() || topic.is_empty() {
            return Err("APNS_KEY also needs APNS_KEY_ID, APNS_TEAM_ID, and APNS_TOPIC");
        }
        // The .p8 file, on one line or not, with or without its BEGIN and END lines.
        let body: String = key.replace("\\n", "\n").lines().filter(|l| !l.contains("-----")).flat_map(str::chars).filter(|c| !c.is_whitespace()).collect();
        let der = base64ct::Base64::decode_vec(&body).map_err(|_| "APNS_KEY isn't a .p8 key")?;
        let key = SigningKey::from_pkcs8_der(&der).map_err(|_| "APNS_KEY isn't a .p8 key")?;
        Ok(Some(Apple { key, key_id, team_id, topic, token: Default::default() }))
    }

    fn token(&self, now: i64) -> String {
        let mut t = self.token.lock().unwrap();
        if now - t.0 > 40 * 60 {
            *t = (now, jwt(&self.key, json!({ "alg": "ES256", "kid": self.key_id }), json!({ "iss": self.team_id, "iat": now })));
        }
        t.1.clone()
    }
}

/// This server's push identity. Made on first use.
fn signing_key(app: &App) -> SigningKey {
    if let Some(k) = app.db.value("push_key").and_then(|s| B64::decode_vec(&s).ok()).and_then(|b| SigningKey::from_slice(&b).ok()) {
        return k;
    }
    loop {
        // Almost any 32 bytes are a valid key.
        let bytes = crate::random_bytes(32);
        if let Ok(k) = SigningKey::from_slice(&bytes) {
            app.db.set_value("push_key", &B64::encode_string(&bytes));
            return k;
        }
    }
}

/// What the browser needs to subscribe.
pub fn public_key(app: &App) -> String {
    B64::encode_string(signing_key(app).verifying_key().as_affine().to_sec1_point(false).as_bytes())
}

/// Tells the user's devices about a Bot's message, unless they read it within a few seconds.
pub fn notify(app: &Arc<App>, bot_id: &str, text: &str) {
    let (app, bot_id, text) = (app.clone(), bot_id.to_string(), crate::adapters::short(text));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        let Some(bot) = app.db.bot(&bot_id).filter(|b| b.unread) else { return };
        send(&app, &bot.name, &text, &bot_id).await;
    });
}

/// Sends to every device. Returns how many accepted it.
pub async fn send(app: &App, title: &str, body: &str, bot_id: &str) -> usize {
    let payload = json!({ "title": title, "body": body, "bot": bot_id });
    let key = signing_key(app);
    let mut sent = 0;
    for d in app.db.devices() {
        let answer = if d.key.is_empty() { send_apple(app, &d, &payload).await } else { send_web(app, &d, &key, &payload).await };
        match answer {
            Some(s) if s.is_success() => sent += 1,
            Some(s) if s.as_u16() == 404 || s.as_u16() == 410 => app.db.delete_device(&d.endpoint), // it unsubscribed
            Some(s) => eprintln!("Push service answered {s}"),
            None => eprintln!("Couldn't reach a push service"),
        }
    }
    sent
}

async fn send_apple(app: &App, d: &Device, payload: &Value) -> Option<reqwest::StatusCode> {
    let apple = app.apple.as_ref()?;
    let body = json!({ "aps": { "alert": { "title": payload["title"], "body": payload["body"] }, "sound": "default" }, "bot": payload["bot"] });
    let req = app
        .http
        .post(&d.endpoint)
        .timeout(Duration::from_secs(20))
        .header("authorization", format!("bearer {}", apple.token(now() / 1000)))
        .header("apns-topic", &apple.topic)
        .header("apns-push-type", "alert")
        .header("apns-expiration", (now() / 1000 + 43200).to_string())
        .body(body.to_string());
    let res = req.send().await.ok()?;
    let status = res.status();
    if !status.is_success() {
        eprintln!("Apple's push service: {}", res.text().await.unwrap_or_default());
    }
    Some(status)
}

async fn send_web(app: &App, d: &Device, key: &SigningKey, payload: &Value) -> Option<reqwest::StatusCode> {
    let device_key = p256::PublicKey::from_sec1_bytes(&d.key).ok()?;
    let body = web_push_native::encrypt(payload.to_string().into_bytes(), &device_key, &d.auth).ok()?;
    let url = reqwest::Url::parse(&d.endpoint).ok()?;
    let req = app
        .http
        .post(url.clone())
        .timeout(Duration::from_secs(20))
        .header("TTL", "43200")
        .header("Urgency", "high")
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("Authorization", vapid(key, &url.origin().ascii_serialization(), &d.origin, now() / 1000))
        .body(body);
    Some(req.send().await.ok()?.status())
}

/// Proves to the push service who is sending (RFC 8292).
fn vapid(key: &SigningKey, audience: &str, contact: &str, now: i64) -> String {
    let token = jwt(key, json!({ "typ": "JWT", "alg": "ES256" }), json!({ "aud": audience, "exp": now + 12 * 3600, "sub": contact }));
    let public = B64::encode_string(key.verifying_key().as_affine().to_sec1_point(false).as_bytes());
    format!("vapid t={token}, k={public}")
}

fn jwt(key: &SigningKey, head: Value, claims: Value) -> String {
    let part = |v: Value| B64::encode_string(v.to_string().as_bytes());
    let text = format!("{}.{}", part(head), part(claims));
    let sig: Signature = key.sign(text.as_bytes());
    format!("{text}.{}", B64::encode_string(&sig.to_bytes()))
}
