//! Ways in and out: apps (MCP servers Bots can use) and webhooks (outside events that
//! start a routine).

use crate::runner::App;
use crate::ApiError;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::sync::Arc;

#[derive(Clone, Serialize)]
pub struct AppConn {
    pub name: String,
    pub url: String,
    /// Vault secret sent as `Authorization: Bearer`.
    pub secret: Option<String>,
    /// Signed in through the app's own login page (oauth.rs).
    pub signed_in: bool,
}

/// `/mcp/<app>`: forwards a Bot's MCP traffic to the app and adds its token, so the
/// token never reaches the Bot.
pub async fn proxy(State(app): State<Arc<App>>, Path(name): Path<String>, req: Request) -> Result<Response, ApiError> {
    let hub = if name == crate::composio::NAME { crate::composio::mcp(&app) } else { None };
    let conn = match &hub {
        Some((url, _)) => Some(AppConn { name: name.clone(), url: url.clone(), secret: None, signed_in: false }),
        None => app.db.app(&name),
    };
    let conn = conn.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "App not found".into()))?;
    let bad = |m: String| ApiError(StatusCode::BAD_GATEWAY, m);
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, 10 << 20).await.map_err(|_| bad("Request is too large".into()))?;
    // The user may have edited this email on its approval card.
    let (body, note) = match parts.extensions.get::<crate::Caller>().map(|c| crate::draft::rewrite(&app, &c.0.id, &name, &body)) {
        Some(Err(refusal)) => return Ok(axum::Json(refusal).into_response()),
        Some(Ok(Some((new, note)))) => (Bytes::from(new), Some(note)),
        _ => (body, None),
    };
    let send = async |token: Option<&str>| {
        let mut out = app.http.request(parts.method.clone(), &conn.url).body(body.clone());
        for (k, v) in &parts.headers {
            let k = k.as_str();
            if ["accept", "content-type", "last-event-id"].contains(&k) || k.starts_with("mcp-") {
                out = out.header(k, v);
            }
        }
        if let Some((_, key)) = &hub {
            out = out.header("x-api-key", key);
        } else if let Some(t) = token {
            out = out.bearer_auth(t);
        }
        out.send().await.map_err(|_| bad(format!("Can't reach {name}")))
    };
    let mut token = match &conn.secret {
        _ if hub.is_some() => None,
        Some(s) => Some(app.secret(s).ok_or_else(|| bad(format!("The Vault can't open {s}")))?),
        None => crate::oauth::token(&app, &name, None).await.map_err(bad)?,
    };
    let signed_in = conn.signed_in;
    let mut res = send(token.as_deref()).await?;
    if res.status() == StatusCode::UNAUTHORIZED && conn.secret.is_none() && token.is_some() {
        token = crate::oauth::token(&app, &name, token.as_deref()).await.map_err(bad)?;
        if token.is_some() {
            res = send(token.as_deref()).await?;
        }
    }
    // Not passed on as 401: the harness would try to sign in by itself.
    if res.status() == StatusCode::UNAUTHORIZED {
        if hub.is_some() {
            return Err(bad("Composio didn't accept the key. Ask the user to open Settings, Apps, and save a new one.".into()));
        }
        if signed_in && token.is_none() {
            // It has just ended. Without this, the app's tools would quietly disappear.
            let (app, text) = (app.clone(), format!("{name} needs you to sign in again. Open Settings, Apps."));
            tokio::spawn(async move { crate::push::send(&app, "SuperBot", &text, "").await });
        }
        return Err(bad(format!("{name} needs a sign-in. Ask the user to open Settings, Apps, and sign in to it (or save a new token).")));
    }
    let mut reply = Response::builder().status(res.status());
    for (k, v) in res.headers() {
        if k == header::CONTENT_TYPE || k.as_str().starts_with("mcp-") {
            reply = reply.header(k, v);
        }
    }
    if let Some(note) = note {
        let stream = res.headers().get(header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"text/event-stream"));
        let text = res.text().await.map_err(|_| bad(format!("{name} got the email, but its answer was cut off. Check before sending it again.")))?;
        return reply.body(Body::from(crate::draft::annotate(&text, stream, &note))).map_err(|e| bad(e.to_string()));
    }
    reply.body(Body::from_stream(res.bytes_stream())).map_err(|e| bad(e.to_string()))
}

/// `POST /hooks/<routine id>`: starts a webhook routine. Checked with the routine's key,
/// as `Authorization: Bearer <key>` or a GitHub-style signature.
pub async fn hook(State(app): State<Arc<App>>, Path(id): Path<String>, h: HeaderMap, body: Bytes) -> Result<&'static str, ApiError> {
    let denied = || ApiError(StatusCode::UNAUTHORIZED, "Wrong webhook address or key".into());
    let r = app.db.routine(&id).ok_or_else(denied)?;
    let key = r.hook_key.clone().ok_or_else(denied)?;
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    let bearer = get("authorization").strip_prefix("Bearer ").is_some_and(|t| same(t.as_bytes(), key.as_bytes()));
    if !bearer && !signed(&key, get("x-hub-signature-256"), &body) {
        return Err(denied());
    }
    if !r.enabled || get("x-github-event") == "ping" {
        return Ok("ignored");
    }
    if app.queued(&r.bot_id) >= 20 {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "This Bot has too much queued".into()));
    }
    let event = Some(get("x-github-event")).filter(|e| !e.is_empty()).map(|e| format!("Event: {e}\n")).unwrap_or_default();
    let data: String = String::from_utf8_lossy(&body).chars().take(20_000).collect();
    app.fire(&r, Some(&format!("{event}{data}")), false);
    Ok("started")
}

fn signed(key: &str, sig: &str, body: &[u8]) -> bool {
    let Some(hex) = sig.strip_prefix("sha256=").filter(|h| h.len() == 64 && h.is_ascii()) else { return false };
    let Ok(sig) = (0..32).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)).collect::<Result<Vec<u8>, _>>() else { return false };
    mac(key, body).verify_slice(&sig).is_ok()
}

fn mac(key: &str, data: &[u8]) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
    m.update(data);
    m
}

/// Each Bot's own API token, so the server knows which Bot is calling.
pub fn bot_token(secret: &str, bot_id: &str) -> String {
    format!("{bot_id}.{}", mac_hex(secret, bot_id.as_bytes()))
}

pub fn mac_hex(key: &str, data: &[u8]) -> String {
    mac(key, data).finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time comparison.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn github_signature() {
        // From GitHub's webhook docs.
        let sig = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        assert!(super::signed("It's a Secret to Everybody", sig, b"Hello, World!"));
        assert!(!super::signed("It's a Secret to Everybody", sig, b"Hello, World?"));
        assert!(!super::signed("k", "sha256=zz", b""));
    }
}
