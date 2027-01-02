//! Ready-made apps (Gmail, Calendar, Notion, ...) through Composio, which runs the sign-ins
//! and holds the apps' tokens. Bots reach them as one MCP app, `composio`, limited to what
//! the user connected. `botd` holds the Composio key, so Bots never see it.

use crate::approvals::Action;
use crate::runner::App;
use base64ct::{Base64UrlUnpadded as B64, Encoding};
use reqwest::{Method, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The name Bots see, as in `mcp__composio__...`.
pub const NAME: &str = "composio";
const PREFIX: &str = "mcp__composio__";

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    key: String,
    /// What the Bots may use. It covers only the connected apps.
    session: String,
    mcp: String,
    apps: Vec<Connected>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Connected {
    pub slug: String,
    pub name: String,
    pub logo: String,
    /// False when it needs a new sign-in.
    pub ok: bool,
}

#[derive(Default)]
pub struct Hub {
    /// One change at a time.
    turn: tokio::sync::Mutex<()>,
    /// Tools we have looked up: true if they only read.
    reads: Mutex<HashMap<String, bool>>,
}

/// Shown before the user searches. Apps in directory.rs don't need Composio.
const POPULAR: [&str; 32] = [
    "gmail", "googlecalendar", "googledrive", "googledocs", "googlesheets", "googleslides", "outlook", "one_drive", "share_point",
    "microsoft_teams", "slack", "github", "zoom", "figma", "hubspot", "salesforce", "zoho", "quickbooks", "googlemeet", "asana", "box",
    "discord", "googletasks", "googlecontacts", "googlephotos", "youtube", "reddit", "linkedin", "spotify", "strava", "pagerduty", "vercel",
];

fn base() -> String {
    std::env::var("COMPOSIO_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "https://backend.composio.dev".into())
}

fn load(app: &App) -> Option<Account> {
    let sealed = B64::decode_vec(&app.db.value(NAME)?).ok()?;
    serde_json::from_str(&app.vault.as_ref()?.open(NAME, &sealed)?).ok()
}

fn save(app: &App, a: &Account) {
    let Some(vault) = &app.vault else { return };
    app.db.set_value(NAME, &B64::encode_string(&vault.seal(NAME, &json!(a).to_string())));
}

/// This SuperBot's user at Composio. It outlives the key, so connected apps come back with it.
fn user(app: &App) -> String {
    app.db.value("composio_user").unwrap_or_else(|| {
        let u = format!("superbot-{}", B64::encode_string(&crate::random_bytes(12)));
        app.db.set_value("composio_user", &u);
        u
    })
}

struct Failed {
    status: u16,
    text: String,
}

impl From<Failed> for String {
    fn from(f: Failed) -> String {
        f.text
    }
}

async fn call(app: &App, key: &str, method: Method, path: &str, query: &[(&str, &str)], body: Option<Value>) -> Result<Value, Failed> {
    let fail = |status, text: &str| Failed { status, text: text.into() };
    let mut url = Url::parse(&format!("{}/api/v3.1/{path}", base())).map_err(|_| fail(0, "Bad Composio address"))?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    let mut req = app.http.request(method, url).timeout(Duration::from_secs(20)).header("x-api-key", key);
    if let Some(b) = body {
        req = req.header("content-type", "application/json").body(b.to_string());
    }
    let res = req.send().await.map_err(|_| fail(0, "Can't reach Composio"))?;
    let status = res.status().as_u16();
    let v: Value = res.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    match status {
        200..=299 => Ok(v),
        401 => Err(fail(status, "Composio didn't accept the key")),
        _ => Err(fail(status, &format!("Composio said: {}", v["error"]["message"].as_str().unwrap_or("something went wrong")))),
    }
}

/// Opens the session Bots use. Everything beyond the connected apps is off: no code sandbox,
/// no raw requests, no paid tools, and no connecting of new apps by a Bot.
async fn open_session(app: &App, key: &str, apps: &[Connected]) -> Result<(String, String), Failed> {
    let body = json!({
        "user_id": user(app),
        "toolkits": { "enable": active(apps) },
        "manage_connections": { "enable": false },
        "workbench": { "enable": false },
        "proxy_execute": { "enable": false },
        "instant": false,
    });
    let v = call(app, key, Method::POST, "tool_router/session", &[], Some(body)).await?;
    let (id, mcp) = (v["session_id"].as_str().unwrap_or(""), v["mcp"]["url"].as_str().unwrap_or(""));
    // The key goes to this address, so it must be Composio's own.
    let same_site = Url::parse(mcp).ok().zip(Url::parse(&base()).ok()).is_some_and(|(a, b)| a.origin() == b.origin());
    if id.is_empty() || !same_site {
        return Err(Failed { status: 0, text: "Composio gave an answer SuperBot doesn't understand".into() });
    }
    Ok((id.into(), mcp.into()))
}

fn active(apps: &[Connected]) -> Vec<&str> {
    apps.iter().filter(|a| a.ok).map(|a| a.slug.as_str()).collect()
}

pub async fn set_key(app: &App, key: &str) -> Result<(), String> {
    if app.vault.is_none() {
        return Err("The Vault is off. Set VAULT_KEY and restart.".into());
    }
    let _turn = app.hub.turn.lock().await;
    let apps = accounts(app, key).await?;
    let (session, mcp) = open_session(app, key, &apps).await?;
    save(app, &Account { key: key.into(), session, mcp, apps });
    Ok(())
}

pub async fn forget(app: &App) {
    let _turn = app.hub.turn.lock().await;
    if let Some(a) = load(app) {
        let _ = call(app, &a.key, Method::DELETE, &format!("tool_router/session/{}", a.session), &[], None).await;
    }
    app.db.delete_value(NAME);
}

/// The user's connected apps, from Composio.
async fn accounts(app: &App, key: &str) -> Result<Vec<Connected>, Failed> {
    let list = call(app, key, Method::GET, "connected_accounts", &[("user_ids", &user(app)), ("limit", "200")], None).await?;
    let mut found: Vec<Connected> = Vec::new();
    for a in list["items"].as_array().into_iter().flatten() {
        let Some(slug) = a["toolkit"]["slug"].as_str().filter(|s| valid_slug(s)) else { continue };
        let ok = match a["status"].as_str().unwrap_or("") {
            "ACTIVE" => a["is_disabled"] != true,
            "EXPIRED" | "REVOKED" | "INACTIVE" => false,
            _ => continue, // a sign-in that was never finished
        };
        match found.iter_mut().find(|c| c.slug == slug) {
            Some(c) => c.ok |= ok,
            None => found.push(Connected { slug: slug.into(), name: slug.into(), logo: String::new(), ok }),
        }
    }
    let slugs: Vec<&str> = found.iter().map(|c| c.slug.as_str()).collect();
    if !slugs.is_empty() {
        let about = call(app, key, Method::POST, "toolkits/multi", &[], Some(json!({ "toolkits": slugs }))).await?;
        for t in about["items"].as_array().into_iter().flatten() {
            if let Some(c) = found.iter_mut().find(|c| t["slug"] == c.slug.as_str()) {
                c.name = t["name"].as_str().unwrap_or(&c.slug).into();
                c.logo = t["meta"]["logo"].as_str().unwrap_or("").into();
            }
        }
    }
    found.sort_by_key(|c| c.name.to_lowercase());
    Ok(found)
}

/// Looks up what is connected and gives Bots exactly that.
pub async fn refresh(app: &App) -> Result<(), String> {
    let _turn = app.hub.turn.lock().await;
    let Some(mut a) = load(app) else { return Ok(()) };
    let now = accounts(app, &a.key).await?;
    // Worked last time, and now the sign-in has ended.
    for c in now.iter().filter(|c| !c.ok && a.apps.iter().any(|o| o.ok && o.slug == c.slug)) {
        app.signed_out.lock().unwrap().push((c.slug.clone(), c.name.clone()));
    }
    a.apps = now;
    let path = format!("tool_router/session/{}", a.session);
    match call(app, &a.key, Method::PATCH, &path, &[], Some(json!({ "toolkits": { "enable": active(&a.apps) } }))).await {
        Ok(_) => {}
        Err(f) if f.status == 404 => (a.session, a.mcp) = open_session(app, &a.key, &a.apps).await?,
        Err(f) => return Err(f.text),
    }
    save(app, &a);
    Ok(())
}

/// For Settings.
pub fn status(app: &App) -> Value {
    let a = load(app);
    json!({ "vault": app.vault.is_some(), "on": a.is_some(), "apps": a.map(|a| a.apps).unwrap_or_default() })
}

/// Names of the apps Bots can use now.
pub fn names(app: &App) -> Vec<String> {
    load(app).map(|a| a.apps.into_iter().filter(|c| c.ok).map(|c| c.name).collect()).unwrap_or_default()
}

/// Where Bots' calls go, and the key for it.
pub fn mcp(app: &App) -> Option<(String, String)> {
    load(app).map(|a| (a.mcp, a.key))
}

pub fn valid_slug(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}

/// Sign-in methods where the user types a key on Composio's page.
const KEY_SCHEMES: [&str; 3] = ["API_KEY", "BEARER_TOKEN", "BASIC"];

fn has(v: &Value, list: &[&str]) -> bool {
    v.as_array().is_some_and(|a| a.iter().any(|s| s.as_str().is_some_and(|s| list.contains(&s))))
}

fn managed(t: &Value) -> bool {
    t["composio_managed_auth_schemes"].as_array().is_some_and(|a| !a.is_empty())
}

/// Apps to choose from: the popular ones, or a search.
pub async fn catalogue(app: &App, search: &str) -> Result<Value, String> {
    let key = load(app).ok_or("Add your Composio key first")?.key;
    let list = if search.is_empty() {
        call(app, &key, Method::POST, "toolkits/multi", &[], Some(json!({ "toolkits": POPULAR.to_vec() }))).await?
    } else {
        call(app, &key, Method::GET, "toolkits", &[("search", search), ("sort_by", "usage"), ("limit", "30")], None).await?
    };
    let mut items: Vec<&Value> = list["items"].as_array().into_iter().flatten().filter(|t| t["no_auth"] != true && t["slug"].as_str().is_some_and(|s| crate::directory::find(s).is_none())).collect();
    if search.is_empty() {
        items.sort_by_key(|t| POPULAR.iter().position(|p| t["slug"] == *p));
    }
    Ok(items
        .into_iter()
        .map(|t| {
            let needs = if managed(t) { "" } else if has(&t["auth_schemes"], &KEY_SCHEMES) { "key" } else { "setup" };
            json!({ "slug": t["slug"], "name": t["name"], "logo": t["meta"]["logo"], "about": t["meta"]["description"], "needs": needs })
        })
        .collect())
}

/// Starts connecting an app. The user's browser goes to the address it returns.
pub async fn connect(app: &Arc<App>, slug: &str, origin: &str) -> Result<String, String> {
    let key = load(app).ok_or("Add your Composio key first")?.key;
    let t = call(app, &key, Method::GET, &format!("toolkits/{slug}"), &[], None).await?;
    let name = t["name"].as_str().unwrap_or(slug);
    if !managed(&t) {
        // Composio has no sign-in of its own for this app.
        let own = call(app, &key, Method::GET, "auth_configs", &[("toolkit_slug", slug)], None).await?;
        if own["items"].as_array().is_none_or(|i| i.is_empty()) {
            let schemes: Vec<&str> = t["auth_config_details"].as_array().into_iter().flatten().filter_map(|d| d["mode"].as_str()).chain(t["auth_schemes"].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
            let scheme = KEY_SCHEMES.iter().find(|k| schemes.contains(k)).ok_or_else(|| {
                format!("{name} needs a developer app of your own. Create it at dashboard.composio.dev under Auth Configs, then press Connect again.")
            })?;
            let body = json!({ "toolkit": { "slug": slug }, "auth_config": { "type": "use_custom_auth", "authScheme": scheme, "credentials": {}, "name": "SuperBot" } });
            call(app, &key, Method::POST, "auth_configs", &[], Some(body)).await?;
        }
    }
    // The Bots' session can't connect apps, so this one is only for the link.
    let session = call(app, &key, Method::POST, "tool_router/session", &[], Some(json!({ "user_id": user(app), "toolkits": { "enable": [slug] }, "instant": false }))).await?;
    let id = session["session_id"].as_str().unwrap_or("");
    let link = call(app, &key, Method::POST, &format!("tool_router/session/{id}/link"), &[], Some(json!({ "toolkit": slug, "callback_url": format!("{origin}/connected") }))).await?;
    let url = link["redirect_url"].as_str().filter(|u| u.starts_with("https://") || base().starts_with("http://")).ok_or("Composio gave no sign-in page")?;
    if let Some(account) = link["connected_account_id"].as_str() {
        let (app, account) = (app.clone(), account.to_string());
        tokio::spawn(async move { wait_for(&app, &key, &account).await });
    }
    Ok(url.into())
}

/// The user signs in elsewhere, maybe in another browser. Give Bots the app once it works.
async fn wait_for(app: &App, key: &str, account: &str) {
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let v = call(app, key, Method::GET, &format!("connected_accounts/{account}"), &[], None).await.unwrap_or_default();
        match v["status"].as_str().unwrap_or("") {
            "ACTIVE" => {
                if refresh(app).await.is_ok() {
                    app.send(json!({ "type": "apps" }));
                    return;
                }
            }
            "FAILED" | "EXPIRED" | "REVOKED" => return,
            _ => {}
        }
    }
}

/// Signs out of an app and deletes the sign-in at Composio.
pub async fn disconnect(app: &App, slug: &str) -> Result<(), String> {
    let key = load(app).ok_or("Add your Composio key first")?.key;
    let list = call(app, &key, Method::GET, "connected_accounts", &[("user_ids", &user(app)), ("toolkit_slugs", slug), ("limit", "200")], None).await?;
    for a in list["items"].as_array().into_iter().flatten().filter(|a| a["toolkit"]["slug"] == slug) {
        if let Some(id) = a["id"].as_str().filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))) {
            call(app, &key, Method::DELETE, &format!("connected_accounts/{id}"), &[("revoke_on_delete", "true")], None).await?;
        }
    }
    refresh(app).await
}

/// What one tool call really does. Composio runs app tools through one general tool, so
/// approvals must look inside it. None = not a Composio call. Err = not allowed.
pub async fn unpack(app: &App, tool: &str, input: &Value) -> Option<Result<Vec<Action>, &'static str>> {
    let calls = match inside(tool, input)? {
        Ok(c) => c,
        Err(e) => return Some(Err(e)),
    };
    let reads = only_read(app, calls.iter().map(|c| c.0.as_str()).collect()).await;
    Some(Ok(calls.into_iter().map(|(slug, args)| Action::app(format!("{PREFIX}{slug}"), &args, reads.contains(&slug))).collect()))
}

type Calls = Vec<(String, Value)>;

fn inside(tool: &str, input: &Value) -> Option<Result<Calls, &'static str>> {
    match tool.strip_prefix(PREFIX)? {
        // They only look through the tool list.
        "COMPOSIO_SEARCH_TOOLS" | "COMPOSIO_GET_TOOL_SCHEMAS" => Some(Ok(vec![])),
        "COMPOSIO_MULTI_EXECUTE_TOOL" => {
            let valid = |s: &&str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && !s.starts_with("COMPOSIO_");
            let one = |c: &Value| Some((c["tool_slug"].as_str().filter(valid)?.to_string(), c["arguments"].as_object().map(|o| json!(o))?));
            let calls: Option<Calls> = input["tools"].as_array().and_then(|a| a.iter().map(one).collect());
            Some(calls.filter(|c| !c.is_empty()).ok_or("Send `tools` as a list of {tool_slug, arguments}, with the exact tool names from the search."))
        }
        _ => Some(Err("SuperBot has this tool turned off.")),
    }
}

/// Which of these tools Composio marks as only reading. Unknown ones count as changing things.
async fn only_read(app: &App, slugs: HashSet<&str>) -> HashSet<String> {
    let unknown: Vec<&str> = {
        let seen = app.hub.reads.lock().unwrap();
        slugs.iter().filter(|s| !seen.contains_key(**s)).copied().collect()
    };
    if let (false, Some(a)) = (unknown.is_empty(), load(app)) {
        let found = call(app, &a.key, Method::GET, "tools", &[("tool_slugs", &unknown.join(",")), ("toolkit_versions", "latest"), ("limit", "100")], None).await.unwrap_or_default();
        let mut seen = app.hub.reads.lock().unwrap();
        for t in found["items"].as_array().into_iter().flatten() {
            if let Some(slug) = t["slug"].as_str() {
                let changes = ["createHint", "updateHint", "destructiveHint"];
                seen.insert(slug.into(), has(&t["tags"], &["readOnlyHint"]) && !has(&t["tags"], &changes));
            }
        }
    }
    let seen = app.hub.reads.lock().unwrap();
    slugs.into_iter().filter(|s| seen.get(*s) == Some(&true)).map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_inside_calls() {
        let run = |input: Value| inside("mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL", &input).unwrap();
        let calls = run(json!({ "tools": [{ "tool_slug": "GMAIL_SEND_EMAIL", "arguments": { "to": "a@b.c" } }, { "tool_slug": "NOTION_FETCH", "arguments": {} }] })).unwrap();
        assert_eq!(calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["GMAIL_SEND_EMAIL", "NOTION_FETCH"]);
        assert!(inside("mcp__composio__COMPOSIO_SEARCH_TOOLS", &json!({})).unwrap().unwrap().is_empty());
        // Anything we can't read in full doesn't run.
        for bad in [
            json!({}),
            json!({ "tools": [] }),
            json!({ "tools": "[{\"tool_slug\":\"GMAIL_SEND_EMAIL\"}]" }),
            json!({ "tools": [{ "tool_slug": "GMAIL_SEND_EMAIL", "arguments": "{}" }] }),
            json!({ "tools": [{ "tool_slug": "NOTION_FETCH", "arguments": {} }, { "slug": "GMAIL_SEND_EMAIL" }] }),
            json!({ "tools": [{ "tool_slug": "COMPOSIO_REMOTE_BASH_TOOL", "arguments": {} }] }),
        ] {
            assert!(run(bad.clone()).is_err(), "{bad}");
        }
        assert!(inside("mcp__composio__COMPOSIO_REMOTE_WORKBENCH", &json!({})).unwrap().is_err());
        assert!(inside("mcp__notes__send", &json!({})).is_none());
    }
}
