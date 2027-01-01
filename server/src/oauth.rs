//! Sign-in for apps (the MCP authorization flow: OAuth 2.1 with PKCE). SuperBot finds the
//! app's sign-in service, registers itself, and keeps the tokens encrypted. Bots never see them.

use crate::connect::AppConn;
use crate::db::now;
use crate::runner::App;
use base64ct::{Base64UrlUnpadded as B64, Encoding};
use reqwest::{header, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// What it takes to get and renew tokens.
#[derive(Clone, Serialize, Deserialize)]
struct Client {
    token_url: String,
    id: String,
    secret: Option<String>,
    /// The secret goes in the form, not in a Basic header.
    post: bool,
    resource: String,
}

#[derive(Serialize, Deserialize)]
struct Tokens {
    client: Client,
    access: String,
    refresh: Option<String>,
    /// Milliseconds; 0 = unknown.
    expires: i64,
}

/// A sign-in the user has started in the browser.
pub struct Pending {
    app: String,
    app_url: String,
    client: Client,
    verifier: String,
    redirect: String,
    at: i64,
}

fn key(app: &str) -> String {
    format!("oauth:{app}")
}

pub fn forget(app: &App, name: &str) {
    app.db.delete_value(&key(name));
}

/// The app ended the sign-in. watch.rs tells the user.
fn ended(app: &App, name: &str) {
    forget(app, name);
    let label = crate::directory::find(name).map_or(name, |e| e.title);
    app.signed_out.lock().unwrap().push((name.into(), label.into()));
}

fn load(app: &App, name: &str) -> Option<Tokens> {
    let sealed = B64::decode_vec(&app.db.value(&key(name))?).ok()?;
    serde_json::from_str(&app.vault.as_ref()?.open(&key(name), &sealed)?).ok()
}

fn save(app: &App, name: &str, t: &Tokens) {
    let Some(vault) = &app.vault else { return };
    app.db.set_value(&key(name), &B64::encode_string(&vault.seal(&key(name), &json!(t).to_string())));
}

/// Sign-in addresses must be https. An app on this machine may use http.
fn safe(url: &str, app_url: &Url) -> Result<Url, String> {
    let u = Url::parse(url).map_err(|_| "The app gave a bad sign-in address")?;
    let local = |u: &Url| u.host_str().is_some_and(|h| ["localhost", "127.0.0.1"].contains(&h));
    if u.scheme() == "https" || (u.scheme() == "http" && local(&u) && local(app_url)) { Ok(u) } else { Err("The app's sign-in address isn't https".into()) }
}

async fn get_json(app: &App, url: &str, app_url: &Url) -> Option<Value> {
    let res = app.http.get(safe(url, app_url).ok()?).timeout(Duration::from_secs(15)).header("accept", "application/json").send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    serde_json::from_str(&res.text().await.ok()?).ok()
}

/// One `name="value"` from a WWW-Authenticate header.
fn param(h: &str, name: &str) -> Option<String> {
    let rest = h.split(&format!("{name}=\"")).nth(1)?;
    Some(rest.split('"').next()?.to_string())
}

/// Finds the sign-in service and registers. Returns where to send the user's browser.
pub async fn begin(app: &App, conn: &AppConn, origin: &str) -> Result<String, String> {
    if app.vault.is_none() {
        return Err("The Vault is off. Set VAULT_KEY and restart.".into());
    }
    let app_url = Url::parse(&conn.url).map_err(|_| "Bad app address")?;
    let root = app_url.origin().ascii_serialization();
    let path = app_url.path().trim_end_matches('/');

    // 1. The app says it needs a sign-in, and maybe where.
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "SuperBot", "version": env!("CARGO_PKG_VERSION") } } });
    let req = app.http.post(app_url.clone()).timeout(Duration::from_secs(15)).header("content-type", "application/json").header("accept", "application/json, text/event-stream");
    let res = req.body(hello.to_string()).send().await.map_err(|_| "Can't reach the app")?;
    if res.status().is_success() {
        return Err("This app doesn't need a sign-in.".into());
    }
    let hint = res.headers().get(header::WWW_AUTHENTICATE).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();

    // 2. Which service signs people in for it. Older apps do it themselves.
    let mut about = None;
    for u in param(&hint, "resource_metadata").into_iter().chain([format!("{root}/.well-known/oauth-protected-resource{path}"), format!("{root}/.well-known/oauth-protected-resource")]) {
        about = get_json(app, &u, &app_url).await;
        if about.is_some() {
            break;
        }
    }
    let about = about.unwrap_or_default();
    let resource = about["resource"].as_str().unwrap_or(&conn.url).to_string();
    if Url::parse(&resource).ok().is_none_or(|r| r.origin() != app_url.origin()) {
        return Err("The app's sign-in details are for another site".into());
    }
    let issuer = about["authorization_servers"][0].as_str().unwrap_or(&root).trim_end_matches('/').to_string();
    let iss = safe(&issuer, &app_url)?;
    let (iroot, ipath) = (iss.origin().ascii_serialization(), iss.path().trim_end_matches('/'));

    // 3. That service's addresses.
    let mut meta = None;
    for u in [format!("{iroot}/.well-known/oauth-authorization-server{ipath}"), format!("{iroot}/.well-known/openid-configuration{ipath}"), format!("{issuer}/.well-known/openid-configuration")] {
        meta = get_json(app, &u, &app_url).await.filter(|m| m["issuer"].as_str().map(|i| i.trim_end_matches('/')) == Some(&issuer));
        if meta.is_some() {
            break;
        }
    }
    let meta = meta.ok_or("This app has no sign-in that SuperBot understands. Try a token from the Vault instead.")?;
    let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect::<Vec<_>>();
    if !list(&meta["code_challenge_methods_supported"]).iter().any(|m| m == "S256") {
        return Err("This app's sign-in is too old to be safe (no PKCE)".into());
    }
    let endpoint = |k: &str| safe(meta[k].as_str().unwrap_or(""), &app_url);
    let (authorize, token_url) = (endpoint("authorization_endpoint")?, endpoint("token_endpoint")?);

    // 4. Register SuperBot there.
    let register = endpoint("registration_endpoint").map_err(|_| "This app only accepts programs it knows. Make a token on its website, save it in the Vault, and choose it here.")?;
    let redirect = format!("{origin}/oauth/callback");
    let body = json!({ "client_name": "SuperBot", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none" });
    let res = app.http.post(register).timeout(Duration::from_secs(15)).header("content-type", "application/json").body(body.to_string()).send().await.map_err(|_| "Can't reach the sign-in service")?;
    let reg: Value = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let id = reg["client_id"].as_str().ok_or_else(|| format!("The sign-in service refused SuperBot: {}", reg["error_description"].as_str().or(reg["error"].as_str()).unwrap_or("no reason given")))?;
    let client = Client {
        token_url: token_url.into(),
        id: id.into(),
        secret: reg["client_secret"].as_str().filter(|s| !s.is_empty()).map(String::from),
        post: reg["token_endpoint_auth_method"] == "client_secret_post",
        resource,
    };

    // 5. Send the user there.
    let verifier = B64::encode_string(&crate::random_bytes(32));
    let state = B64::encode_string(&crate::random_bytes(24));
    let mut scopes = param(&hint, "scope").map(|s| s.split(' ').map(String::from).collect()).unwrap_or_else(|| list(&about["scopes_supported"]));
    if !scopes.is_empty() && list(&meta["scopes_supported"]).iter().any(|s| s == "offline_access") && !scopes.iter().any(|s| s == "offline_access") {
        scopes.push("offline_access".into()); // stay signed in
    }
    let mut url = authorize;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code").append_pair("client_id", &client.id).append_pair("redirect_uri", &redirect);
        q.append_pair("state", &state).append_pair("code_challenge", &B64::encode_string(&Sha256::digest(verifier.as_bytes()))).append_pair("code_challenge_method", "S256");
        q.append_pair("resource", &client.resource);
        if !scopes.is_empty() {
            q.append_pair("scope", &scopes.join(" "));
        }
    }
    let mut all = app.logins.lock().unwrap();
    all.retain(|_, p| now() - p.at < 10 * 60_000);
    all.insert(state, Pending { app: conn.name.clone(), app_url: conn.url.clone(), client, verifier, redirect, at: now() });
    Ok(url.into())
}

/// The browser came back. `state` is a one-time secret that only this sign-in knows, so
/// this works in a browser that isn't logged in to SuperBot (Safari, from the iPhone app).
pub async fn finish(app: &App, code: &str, state: &str) -> Result<String, String> {
    let p = app.logins.lock().unwrap().remove(state).filter(|p| now() - p.at < 10 * 60_000).ok_or("This sign-in has expired. Start again in Settings.")?;
    let t = request(app, &p.client, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &p.redirect), ("code_verifier", &p.verifier)]).await?;
    // The app may have been removed or changed meanwhile.
    if app.db.app(&p.app).is_none_or(|a| a.url != p.app_url) {
        return Err("The app was changed. Start again in Settings.".into());
    }
    save(app, &p.app, &t);
    Ok(p.app)
}

async fn request(app: &App, c: &Client, fields: &[(&str, &str)]) -> Result<Tokens, String> {
    let mut form = Url::parse("http://form").unwrap(); // only for its encoder
    form.query_pairs_mut().extend_pairs(fields).append_pair("client_id", &c.id).append_pair("resource", &c.resource);
    let mut req = app.http.post(&c.token_url).timeout(Duration::from_secs(20)).header("content-type", "application/x-www-form-urlencoded").header("accept", "application/json");
    match &c.secret {
        Some(s) if c.post => { form.query_pairs_mut().append_pair("client_secret", s); }
        Some(s) => req = req.basic_auth(&c.id, Some(s)),
        None => {}
    }
    let res = req.body(form.query().unwrap_or("").to_string()).send().await.map_err(|_| "Can't reach the sign-in service")?;
    // 4xx: the service said no. Anything else may work later.
    let refused = res.status().is_client_error() && res.status() != 429;
    let v: Value = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let Some(access) = v["access_token"].as_str() else {
        return Err(if refused { REFUSED.into() } else { "The sign-in service has a problem. Try again later.".into() });
    };
    Ok(Tokens {
        client: c.clone(),
        access: access.into(),
        refresh: v["refresh_token"].as_str().map(String::from),
        expires: v["expires_in"].as_i64().map_or(0, |s| now() + s * 1000),
    })
}

const REFUSED: &str = "The sign-in service said no";

/// The app's current token, renewed if it is about to expire or `stale` was just refused.
/// None if the user has to sign in.
pub async fn token(app: &App, name: &str, stale: Option<&str>) -> Result<Option<String>, String> {
    // One at a time: a refresh token often works only once.
    let _turn = app.renewing.lock().await;
    let Some(t) = load(app, name) else { return Ok(None) };
    let fresh = t.expires == 0 || t.expires > now() + 60_000;
    if fresh && stale != Some(&t.access) {
        return Ok(Some(t.access));
    }
    let Some(refresh) = &t.refresh else {
        ended(app, name);
        return Ok(None);
    };
    match request(app, &t.client, &[("grant_type", "refresh_token"), ("refresh_token", refresh)]).await {
        Ok(mut new) => {
            new.refresh = new.refresh.or(t.refresh);
            save(app, name, &new);
            Ok(Some(new.access))
        }
        Err(e) if e == REFUSED => {
            ended(app, name);
            Ok(None)
        }
        Err(e) => Err(e),
    }
}
