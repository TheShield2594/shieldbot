//! botd: the server. Owns Bots, chats, memory files, and routines; runs each Bot
//! on its harness (Claude Code, Codex, or Pi); serves the web app and its API.

mod adapters;
mod approvals;
mod backup;
mod composio;
mod connect;
mod cron;
mod db;
mod directory;
mod draft;
mod files;
mod login;
mod mail;
mod oauth;
mod push;
mod runner;
mod screen;
mod slack;
mod vault;
mod watch;

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, patch, post};
use axum::{Extension, Json, Router};
use connect::same;
use db::{BotPatch, Db};
use login::Login;
use runner::{App, Config};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

type AppState = Arc<App>;

static LOGIN: OnceLock<Login> = OnceLock::new();
static WEB_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

const COLORS: [&str; 11] = ["#f5f5f5", "#9a6b3f", "#e5484d", "#e8702e", "#e9a23b", "#4cc06a", "#4fb5a5", "#3b82f6", "#8b5cf6", "#e64a9c", "#7a7a7a"];
const SHAPES: [&str; 19] = [
    "waddle", "drop", "cloud", "bean", "onigiri", "peanut", "pebble", "square", "jelly", "gem", "gear", "heart",
    // Animated, from web/open-bot-avatar.js
    "controller", "barbell", "mug", "lightbulb", "chat", "sprout", "watering-can",
];

fn env(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    use std::io::Read;
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("read /dev/urandom");
    b
}

pub fn short_id() -> String {
    random_bytes(4).iter().map(|x| format!("{x:02x}")).collect()
}

fn pick<'a>(a: &[&'a str]) -> &'a str {
    a[random_bytes(1)[0] as usize % a.len()]
}

fn main() {
    // `botd health`: for Docker's health check. Needs no curl and no secrets.
    if std::env::args().nth(1).as_deref() == Some("health") {
        use std::io::{Read, Write};
        let mut reply = String::new();
        let ok = std::net::TcpStream::connect(format!("127.0.0.1:{}", env("PORT", "3000")))
            .and_then(|mut s| s.write_all(b"GET /healthz HTTP/1.0\r\n\r\n").and_then(|_| s.read_to_string(&mut reply)))
            .is_ok_and(|_| reply.contains(" 200 "));
        std::process::exit(if ok { 0 } else { 1 });
    }
    // Bots run as this same Linux user. Keep these from them: out of their
    // environment, and out of /proc/<pid>/environ and debuggers.
    let secrets = (env("AUTH_PASSWORD", ""), env("VAULT_KEY", ""), env("APNS_KEY", ""));
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
    }
    // Safe: no other threads exist yet.
    unsafe {
        std::env::remove_var("AUTH_PASSWORD");
        std::env::remove_var("VAULT_KEY");
        std::env::remove_var("APNS_KEY");
    }
    let abs = |p: String| std::path::absolute(p).expect("bad path");
    let places = backup::Places {
        data: abs(env("DATA_DIR", "data")),
        workspace: abs(env("WORKSPACE_DIR", "workspace")),
        home: abs(env("HOME", "/")),
        daily: Some(env("BACKUP_DIR", "")).filter(|d| !d.is_empty()).map(abs),
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if let Err(e) = backup::command(&args, &places, vault::Vault::new(&secrets.1).as_ref()) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    tokio::runtime::Runtime::new().expect("start runtime").block_on(serve(places, secrets.0, secrets.1, secrets.2));
}

async fn serve(places: backup::Places, password: String, vault_key: String, apns_key: String) {
    let port: u16 = env("PORT", "3000").parse().expect("PORT must be a number");
    let host = env("HOST", "127.0.0.1");
    let default_harness = env("DEFAULT_HARNESS", "claude");
    if password.is_empty() && !["127.0.0.1", "localhost", "::1"].contains(&host.as_str()) {
        eprintln!("Refusing to listen on a public address without AUTH_PASSWORD.");
        std::process::exit(1);
    }
    if adapters::get(&default_harness).is_none() {
        eprintln!("DEFAULT_HARNESS must be one of: {}", adapters::NAMES.join(", "));
        std::process::exit(1);
    }
    if password.is_empty() {
        println!("Warning: no AUTH_PASSWORD. Anyone on this machine, Bots included, can answer approval cards.");
    }
    let _ = LOGIN.set(Login::new(password));
    WEB_DIR.set(std::env::var("WEB_DIR").ok().map(PathBuf::from)).unwrap();

    let (data_dir, workspace) = (places.data.clone(), places.workspace.clone());
    std::fs::create_dir_all(&data_dir).expect("create DATA_DIR");
    std::fs::create_dir_all(&workspace).expect("create WORKSPACE_DIR");
    let _lock = backup::lock(&data_dir).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let db = Db::open(&data_dir.join("app.sqlite")).expect("open database");

    let apple = push::Apple::new(&apns_key, env("APNS_KEY_ID", ""), env("APNS_TEAM_ID", ""), env("APNS_TOPIC", "")).unwrap_or_else(|e| {
        eprintln!("{e}. See docs/phone.md.");
        std::process::exit(1);
    });
    let screens = screen::Screens::from_env(data_dir.join("screens"));
    let app = App::new(db, Config {
        data_dir,
        workspace,
        user_name: env("USER_NAME", "the user"),
        // `botctl` ships next to `botd`.
        bin_dir: std::env::current_exe().unwrap().parent().unwrap().to_path_buf(),
        api_url: format!("http://127.0.0.1:{port}"),
        token_secret: random_bytes(24).iter().map(|x| format!("{x:02x}")).collect(),
        run_timeout: Duration::from_secs(60 * env("RUN_TIMEOUT_MINUTES", "60").parse::<u64>().unwrap_or(60)),
        default_harness,
    }, places, vault::Vault::new(&vault_key), apple, screens);

    // First start: create the primary Bot.
    if app.db.bots().is_empty() {
        let name = env("PRIMARY_BOT_NAME", "Assistant");
        let bot = app.db.create_bot(&name, "#f5f5f5", "waddle", &app.cfg.default_harness, None, true);
        app.init_bot_files(&bot);
    }

    let api = Router::new()
        .route("/state", get(state))
        .route("/events", get(events))
        .route("/harnesses/{name}/models", get(list_models))
        .route("/bots", get(list_bots).post(create_bot))
        .route("/bots/{id}", patch(update_bot).delete(delete_bot))
        .route("/bots/{id}/messages", get(list_messages).post(send_message))
        .route("/bots/{id}/files", post(upload).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/bots/{id}/files/{file}", get(file))
        .route("/share", post(share))
        .route("/suggest", post(suggest))
        .route("/search", get(search))
        .route("/backup", get(backup_status))
        .route("/backup/download", get(backup_download))
        .route("/bots/{id}/read", post(mark_read))
        .route("/bots/{id}/stop", post(stop_bot))
        .route("/bots/{id}/routines", get(list_routines).post(create_routine))
        .route("/routines/{id}", patch(update_routine).delete(delete_routine))
        .route("/routines/{id}/run", post(run_routine))
        .route("/routines/{id}/hook", get(routine_hook))
        .route("/bots/{id}/screen", get(screen_info))
        .route("/guard", post(guard).layer(axum::extract::DefaultBodyLimit::max(50 << 20)))
        .route("/approve", post(approve))
        .route("/rules", get(list_rules).post(add_rule))
        .route("/rules/{id}", delete(delete_rule))
        .route("/secrets", get(list_secrets).post(set_secret))
        .route("/secrets/{name}", delete(delete_secret))
        .route("/secrets/run", post(run_secret))
        .route("/apps", get(list_apps).post(set_app))
        .route("/apps/{name}", delete(delete_app))
        .route("/apps/{name}/login", post(app_login))
        .route("/directory", get(list_directory))
        .route("/directory/{name}", post(add_from_directory))
        .route("/composio", get(hub).post(set_hub).delete(delete_hub))
        .route("/composio/apps", get(hub_apps))
        .route("/composio/apps/{slug}", post(connect_app).delete(disconnect_app))
        .route("/connections", get(connections))
        .route("/connections/{name}", post(set_connection).delete(delete_connection))
        .route("/push", get(push_key).post(push_on).delete(push_off))
        .route("/push/test", post(push_test))
        .route("/skills", get(list_skills))
        .route("/skills/{name}", get(read_skill).delete(delete_skill))
        .route("/ask", post(ask))
        .route("/handoff", post(handoff));
    let router = Router::new()
        .nest("/api", api)
        .route("/mcp/{name}", any(connect::proxy))
        .route("/screen/{port}/", any(screen_proxy))
        .route("/screen/{port}/{*path}", any(screen_proxy))
        .fallback(get(web))
        .layer(middleware::from_fn_with_state(app.clone(), auth))
        .route("/login", post(log_in))
        .route("/logout", post(log_out))
        .route("/oauth/callback", get(app_signed_in))
        .route("/connected", get(app_connected))
        .route("/hooks/{id}", post(connect::hook).layer(axum::extract::DefaultBodyLimit::max(1 << 20)))
        .route("/healthz", get(|| async { Json(json!({ "ok": true })) }))
        .with_state(app.clone());

    app.recover();
    cron::start(app.clone());
    mail::start(app.clone());
    slack::start(app.clone());
    watch::start(app.clone());
    backup::start(app.clone(), env("BACKUP_KEEP", "7").parse().unwrap_or(7));
    if app.screens.is_some() {
        let app = app.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                app.screens.as_ref().unwrap().reap(|id| app.is_running(id)).await;
            }
        });
    }

    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.expect("bind");
    println!("Listening on http://{host}:{port}");
    println!("Harnesses on PATH: {}. Default: {}.", adapters::installed().join(", "), app.cfg.default_harness);
    println!("Screens: {}.", if app.screens.is_some() { "on" } else { "off (install Xvfb and openbox to turn them on)" });

    // On SIGTERM/SIGINT: stop agents (queued work runs after restart), then exit.
    let shutdown_app = app.clone();
    tokio::spawn(async move {
        use tokio::signal::unix::{signal, SignalKind};
        let (mut term, mut int) = (signal(SignalKind::terminate()).unwrap(), signal(SignalKind::interrupt()).unwrap());
        tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
        shutdown_app.shutdown();
        for _ in 0..60 {
            if shutdown_app.is_idle() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        std::process::exit(0);
    });

    axum::serve(listener, router).await.unwrap();
}

// Errors

pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

fn not_found(what: &str) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("{what} not found"))
}

type Res<T = Json<Value>> = Result<T, ApiError>;

// Auth: a login cookie, AUTH_PASSWORD as HTTP Basic (any username), or a Bot's own token.

/// Which Bot is calling. Set only for a valid Bot token.
#[derive(Clone)]
struct Caller(db::Bot);

/// What a Bot may do. Everything else, like answering its own approval cards or
/// changing rules, is for the user.
fn bot_may(app: &App, bot: &db::Bot, method: &str, path: &str) -> bool {
    let p: Vec<&str> = path.trim_matches('/').split('/').collect();
    let own = |id: &str| app.db.routine(id).is_some_and(|r| r.bot_id == bot.id);
    match (method, p.as_slice()) {
        ("GET", ["api", "bots" | "secrets"]) => true,
        ("GET" | "POST", ["api", "bots", id, "routines"]) | ("POST", ["api", "bots", id, "files"]) => *id == bot.id,
        ("PATCH" | "DELETE", ["api", "routines", id]) | ("POST", ["api", "routines", id, "run"]) => own(id),
        ("POST", ["api", "ask" | "handoff" | "guard" | "approve" | "share" | "suggest"] | ["api", "secrets", "run"]) => true,
        (_, ["mcp", _]) => true,
        _ => false,
    }
}

async fn auth(State(app): State<AppState>, mut req: Request, next: Next) -> Response {
    let token = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|h| h.strip_prefix("Bearer "));
    if let Some(token) = token {
        let bot = token.split_once('.').and_then(|(id, _)| app.db.bot(id));
        let Some(bot) = bot.filter(|b| same(token.as_bytes(), connect::bot_token(&app.cfg.token_secret, &b.id).as_bytes())) else {
            return ApiError(StatusCode::UNAUTHORIZED, "Bad token".into()).into_response();
        };
        if !bot_may(&app, &bot, req.method().as_str(), req.uri().path()) {
            return ApiError(StatusCode::FORBIDDEN, "Only the user can do that".into()).into_response();
        }
        req.extensions_mut().insert(Caller(bot));
        return next.run(req).await;
    }
    let login = LOGIN.get().unwrap();
    // The login page's own files hold nothing private.
    let open = ["/styles.css", "/icon.png", "/manifest.webmanifest", "/sw.js"].contains(&req.uri().path());
    if open || login.off() || login.has_session(req.headers(), db::now()) {
        return next.run(req).await;
    }
    // Scripts can send the password as HTTP Basic, with any username.
    let basic = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|h| h.strip_prefix("Basic ")).and_then(base64_decode);
    if let Some(creds) = basic {
        let pass = creds.splitn(2, |b| *b == b':').nth(1).unwrap_or_default();
        if login.try_password(pass).await {
            return next.run(req).await;
        }
    }
    if req.uri().path() == "/" {
        return (StatusCode::UNAUTHORIZED, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], page("login.html")).into_response();
    }
    ApiError(StatusCode::UNAUTHORIZED, "Login required".into()).into_response()
}

async fn log_in(headers: HeaderMap, axum::Form(form): axum::Form<std::collections::HashMap<String, String>>) -> Response {
    let login = LOGIN.get().unwrap();
    if !login.try_password(form.get("password").map_or("", String::as_str).as_bytes()).await {
        return axum::response::Redirect::to("/?wrong").into_response();
    }
    ([(header::SET_COOKIE, login.cookie(&headers, db::now()))], axum::response::Redirect::to("/")).into_response()
}

async fn log_out() -> Response {
    ([(header::SET_COOKIE, LOGIN.get().unwrap().clear())], axum::response::Redirect::to("/")).into_response()
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut buf, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.trim().bytes().filter(|c| *c != b'=') {
        buf = (buf << 6) | T.iter().position(|x| *x == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

// Web app: embedded in the binary. Set WEB_DIR to serve from disk while editing it.

async fn web(uri: axum::http::Uri) -> Response {
    let path = uri.path();
    let file = match path {
        "/" | "/index.html" => "index.html",
        "/app.js" => "app.js",
        "/open-bot-avatar.js" => "open-bot-avatar.js",
        "/styles.css" => "styles.css",
        "/sw.js" => "sw.js",
        "/manifest.webmanifest" => "manifest.webmanifest",
        "/icon.png" => {
            let png: &[u8] = include_bytes!("../../web/icon.png");
            return ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "max-age=86400")], png).into_response();
        }
        _ => return (StatusCode::NOT_FOUND, "Not found").into_response(),
    };
    let kind = match file.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        Some("js") => "text/javascript; charset=utf-8",
        _ => "text/css; charset=utf-8",
    };
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")], page(file)).into_response()
}

fn page(file: &str) -> String {
    match WEB_DIR.get().unwrap() {
        Some(dir) => std::fs::read_to_string(dir.join(file)).unwrap_or_default(),
        None => match file {
            "login.html" => include_str!("../../web/login.html"),
            "sw.js" => include_str!("../../web/sw.js"),
            "manifest.webmanifest" => include_str!("../../web/manifest.webmanifest"),
            "index.html" => include_str!("../../web/index.html"),
            "app.js" => include_str!("../../web/app.js"),
            "open-bot-avatar.js" => include_str!("../../web/open-bot-avatar.js"),
            _ => include_str!("../../web/styles.css"),
        }
        .to_string(),
    }
}

// Live updates: one Server-Sent Events stream with everything.

async fn events(State(app): State<AppState>) -> impl IntoResponse {
    let stream = BroadcastStream::new(app.tx.subscribe()).map(|r| {
        // A slow client that missed events is told to reload its state.
        Ok::<_, Infallible>(Event::default().data(r.unwrap_or_else(|_| r#"{"type":"resync"}"#.into())))
    });
    ([("x-accel-buffering", "no")], Sse::new(stream).keep_alive(KeepAlive::default()))
}

// Bots

async fn state(State(app): State<AppState>) -> Json<Value> {
    let bots: Vec<Value> = app.db.bots().iter().map(|b| app.bot_view(b)).collect();
    Json(json!({
        "me": { "name": env("USER_NAME", "You") },
        "harnesses": adapters::installed(),
        "defaultHarness": app.cfg.default_harness,
        "bots": bots,
    }))
}

/// Models and reasoning efforts the harness offers on this server.
async fn list_models(Path(name): Path<String>) -> Res {
    if adapters::get(&name).is_none() {
        return Err(not_found("Harness"));
    }
    let list = tokio::task::spawn_blocking(move || adapters::models(&name)).await.unwrap_or_default();
    Ok(Json(json!(list)))
}

async fn list_bots(State(app): State<AppState>) -> Json<Value> {
    Json(app.db.bots().iter().map(|b| app.bot_view(b)).collect())
}

fn need_bot(app: &App, id: &str) -> Res<db::Bot> {
    app.db.bot(id).ok_or_else(|| not_found("Bot"))
}

fn bot_patch(v: &Value) -> Res<BotPatch> {
    let mut p = BotPatch::default();
    if let Some(n) = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
        p.name = Some(n.chars().take(60).collect());
    }
    if let Some(c) = v["color"].as_str().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())) {
        p.color = Some(c.into());
    }
    if let Some(s) = v["shape"].as_str().filter(|s| SHAPES.contains(s)) {
        p.shape = Some(s.into());
    }
    if let Some(h) = v["hidden"].as_bool() {
        p.hidden = Some(h);
    }
    match &v["model"] {
        Value::Null if v.get("model").is_some() => p.model = Some(None),
        Value::String(m) => p.model = Some(Some(m.trim().to_string()).filter(|m| !m.is_empty())),
        _ => {}
    }
    // Effort words like "high" or "xhigh". Null = the harness default.
    match &v["effort"] {
        Value::Null if v.get("effort").is_some() => p.effort = Some(None),
        Value::String(e) if e.is_empty() => p.effort = Some(None),
        Value::String(e) if e.len() <= 20 && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
            p.effort = Some(Some(e.clone()))
        }
        Value::String(_) => return Err(bad("Invalid effort")),
        _ => {}
    }
    if let Some(a) = v["approvals"].as_str() {
        if !approvals::MODES.contains(&a) {
            return Err(bad("Approvals must be auto, strict, or off"));
        }
        p.approvals = Some(a.into());
    }
    if let Some(h) = v.get("harness") {
        let h = h.as_str().filter(|h| adapters::get(h).is_some());
        let h = h.ok_or_else(|| bad(format!("Harness must be one of: {}", adapters::NAMES.join(", "))))?;
        p.harness = Some(h.into());
    }
    Ok(p)
}

async fn create_bot(State(app): State<AppState>, Json(v): Json<Value>) -> Res<(StatusCode, Json<Value>)> {
    let p = bot_patch(&v)?;
    let name = p.name.ok_or_else(|| bad("Name is required"))?;
    let harness = p.harness.unwrap_or_else(|| app.cfg.default_harness.clone());
    let bot = app.db.create_bot(
        &name,
        p.color.as_deref().unwrap_or(pick(&COLORS)),
        p.shape.as_deref().unwrap_or(pick(&SHAPES)),
        &harness,
        p.model.flatten().as_deref(),
        false,
    );
    app.init_bot_files(&bot);
    app.push_bot(&bot.id);
    Ok((StatusCode::CREATED, Json(app.bot_view(&bot))))
}

async fn update_bot(State(app): State<AppState>, Path(id): Path<String>, Json(v): Json<Value>) -> Res {
    let bot = need_bot(&app, &id)?;
    let mut p = bot_patch(&v)?;
    if p.harness.as_ref().is_some_and(|h| *h != bot.harness) {
        p.session_id = Some(None); // sessions don't carry across harnesses
    }
    app.db.update_bot(&id, p);
    app.push_bot(&id);
    Ok(Json(app.bot_view(&need_bot(&app, &id)?)))
}

async fn delete_bot(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    if need_bot(&app, &id)?.primary {
        return Err(bad("The primary Bot can't be deleted"));
    }
    app.stop(&id);
    if let Some(screens) = &app.screens {
        screens.remove(&id).await;
    }
    app.db.delete_bot(&id);
    let _ = std::fs::remove_dir_all(files::dir(&app).join(&id));
    app.send(json!({ "type": "botDeleted", "botId": id }));
    Ok(Json(json!({ "ok": true })))
}

async fn mark_read(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    need_bot(&app, &id)?;
    app.db.update_bot(&id, BotPatch { unread: Some(false), ..Default::default() });
    app.push_bot(&id);
    Ok(Json(json!({ "ok": true })))
}

async fn stop_bot(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    need_bot(&app, &id)?;
    app.stop(&id);
    Ok(Json(json!({ "ok": true })))
}

// Messages

type Query = axum::extract::Query<std::collections::HashMap<String, String>>;

/// The newest 200, or a page `before`, `after`, or `around` a message.
async fn list_messages(State(app): State<AppState>, Path(id): Path<String>, q: Query) -> Res {
    need_bot(&app, &id)?;
    let at = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok());
    let list = match (at("before"), at("after"), at("around")) {
        (Some(b), ..) => app.db.messages(&id, b, 100),
        (_, Some(a), _) => app.db.messages_after(&id, a, 100),
        (.., Some(m)) => [app.db.messages(&id, m, 50), app.db.messages_after(&id, m - 1, 100)].concat(),
        _ => app.db.messages(&id, i64::MAX, 200),
    };
    Ok(Json(json!(list)))
}

async fn search(State(app): State<AppState>, q: Query) -> Res {
    Ok(Json(json!(app.db.search(q.get("q").map_or("", String::as_str), q.get("bot").map(String::as_str)))))
}

// Files

async fn upload(State(app): State<AppState>, Path(id): Path<String>, q: Query, body: axum::body::Body) -> Res<(StatusCode, Json<Value>)> {
    need_bot(&app, &id)?;
    let name = q.get("name").map_or("", String::as_str);
    Ok((StatusCode::CREATED, Json(files::save(&app, &id, name, body.into_data_stream()).await.map_err(bad)?)))
}

async fn file(State(app): State<AppState>, Path((id, file)): Path<(String, String)>, q: Query, h: HeaderMap) -> Result<Response, ApiError> {
    let (path, info) = files::find(&app, &id, &file).ok_or_else(|| not_found("File"))?;
    let range = h.get(header::RANGE).and_then(|v| v.to_str().ok());
    files::serve(path, &info, range, q.contains_key("download")).await.map_err(bad)
}

/// `botctl send`: a Bot puts files it uploaded into its chat.
async fn share(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Res {
    let bot = calling(caller)?;
    let list = files::pick(&app, &bot.id, &v["files"]).map_err(bad)?;
    if list.is_empty() {
        return Err(bad("Name at least one file"));
    }
    let m = app.db.add_message_files(&bot.id, "bot", "", None, &list);
    app.db.update_bot(&bot.id, BotPatch { unread: Some(true), ..Default::default() });
    app.push_message(&m);
    Ok(Json(json!({ "ok": true })))
}

// Backups

async fn backup_status(State(app): State<AppState>) -> Json<Value> {
    Json(backup::status(&app))
}

async fn backup_download(State(app): State<AppState>) -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, "application/gzip".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}\"", backup::file_name())),
        (header::CACHE_CONTROL, "no-store".into()),
        (header::HeaderName::from_static("x-accel-buffering"), "no".into()),
    ];
    (headers, backup::download(app))
}

async fn send_message(State(app): State<AppState>, Path(id): Path<String>, Json(v): Json<Value>) -> Res<(StatusCode, Json<Value>)> {
    need_bot(&app, &id)?;
    let list = files::pick(&app, &id, &v["files"]).map_err(bad)?;
    let text = v["text"].as_str().map(str::trim).filter(|t| !t.is_empty() || !list.is_empty()).ok_or_else(|| bad("Text is required"))?;
    let text: String = text.chars().take(100_000).collect();
    // Answering an approval card: the waiting action runs or doesn't. It isn't a chat message.
    if let Some(m) = v["answer"]["messageId"].as_i64().and_then(|mid| app.db.message(mid)).filter(|m| m.bot_id == id)
        && let Some(q) = m.question.as_ref().filter(|q| q["approval"] == json!(true))
    {
        let option = v["answer"]["option"].as_u64().filter(|o| (*o as usize) < q["options"].as_array().map_or(0, Vec::len)).ok_or_else(|| bad("Unknown option"))?;
        // An email the user changed before sending it.
        let edited = match &v["answer"]["draft"] {
            c if c.is_object() && q["draft"].is_object() => Some(draft::edit(&q["draft"], c).map_err(bad)?),
            _ => None,
        };
        if !app.answer_approval(&m, option, edited) {
            return Err(ApiError(StatusCode::CONFLICT, "This card has expired. Ask the Bot to try again.".into()));
        }
        return Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))));
    }
    // Answering a suggested routine: add it, or don't. Not a chat message either.
    if let Some(m) = v["answer"]["messageId"].as_i64().and_then(|mid| app.db.message(mid)).filter(|m| m.bot_id == id)
        && let Some(q) = m.question.as_ref().filter(|q| q["routine"].is_object())
    {
        let option = v["answer"]["option"].as_u64().filter(|o| *o < 2).ok_or_else(|| bad("Unknown option"))?;
        if !q["picked"].is_null() {
            return Err(ApiError(StatusCode::CONFLICT, "You already answered this.".into()));
        }
        let get = |k: &str| q["routine"][k].as_str().unwrap_or("");
        if option == 0 {
            app.db.add_routine(&id, get("name"), get("cron"), get("instruction"), None);
        }
        app.close_card(m.id, json!(option));
        return Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))));
    }
    // Answering a choice card: remember which option was picked.
    if let (Some(mid), Some(opt)) = (v["answer"]["messageId"].as_i64(), v["answer"]["option"].as_u64()) {
        if let Some(mut q) = app.db.message(mid).filter(|m| m.bot_id == id).and_then(|m| m.question) {
            q["picked"] = json!(opt);
            app.db.set_question(mid, &q);
        }
    }
    // Answering a handoff card the Bot is still waiting on: hand the answer to it directly.
    if let Some(tx) = v["answer"]["messageId"].as_i64().and_then(|mid| app.take_handoff(mid)) {
        let msg = app.db.add_message(&id, "user", &text, None, false, Some("done"));
        app.push_message(&msg);
        let _ = tx.send(text);
        return Ok((StatusCode::ACCEPTED, Json(json!(msg))));
    }
    let msg = app.db.add_message_files(&id, "user", &text, Some("queued"), &list);
    app.push_message(&msg);
    app.enqueue(msg.clone());
    Ok((StatusCode::ACCEPTED, Json(json!(msg))))
}

// Bot to Bot: `botctl ask`. Waits for the reply and returns it as plain text.

async fn ask(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Result<String, ApiError> {
    let from = calling(caller)?;
    let to_key = v["to"].as_str().map(str::trim).unwrap_or("");
    let bots = app.db.bots();
    let to = bots
        .iter()
        .find(|b| b.id == to_key)
        .or_else(|| bots.iter().find(|b| b.name.eq_ignore_ascii_case(to_key)))
        .ok_or_else(|| bad(format!("No Bot named \"{to_key}\". Run `botctl bots` to list them.")))?;
    if to.id == from.id {
        return Err(bad("You can't ask yourself"));
    }
    let text = v["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad("Message is required"))?;
    let wait = Duration::from_secs(9 * 60); // under the 10 minute max most harnesses allow a command
    Ok(match app.ask(&from, to, text, wait).await {
        Some(reply) => reply,
        None => format!("{} is still working on it. Their reply will arrive later as a new message.", to.name),
    })
}

// Screens: the live view of a Bot's screen. Opening it starts the screen.

async fn screen_info(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    need_bot(&app, &id)?;
    let off = || ApiError(StatusCode::NOT_FOUND, "Screens are off on this server. Install Xvfb, openbox, and voxl.".into());
    let screens = app.screens.as_ref().filter(|_| screen::on_path("voxl")).ok_or_else(off)?;
    let info = screens.ensure(&id, |b| app.is_running(b)).await;
    let info = info.ok_or_else(|| ApiError(StatusCode::SERVICE_UNAVAILABLE, "All screens are in use. Try again when a Bot finishes.".into()))?;
    Ok(Json(json!({ "url": format!("/screen/{}/?token={}", info.port, info.token) })))
}

async fn screen_proxy(State(app): State<AppState>, req: Request) -> Result<Response, ApiError> {
    let port = req.uri().path().split('/').nth(2).and_then(|p| p.parse::<u16>().ok());
    let port = port.filter(|p| app.screens.as_ref().is_some_and(|s| s.owns_port(*p))).ok_or_else(|| not_found("Screen"))?;
    screen::proxy(req, port).await.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e))
}

// Notifications

async fn push_key(State(app): State<AppState>) -> Json<Value> {
    Json(json!({ "key": push::public_key(&app), "apns": app.apple.is_some() }))
}

async fn push_on(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    app.db.add_device(&push::Device::from_json(&v).ok_or_else(|| bad("Not a valid push subscription"))?);
    Ok(Json(json!({ "ok": true })))
}

async fn push_off(State(app): State<AppState>, Json(v): Json<Value>) -> Json<Value> {
    let endpoint = push::Device::from_json(&v).map(|d| d.endpoint);
    app.db.delete_device(endpoint.as_deref().or(v["endpoint"].as_str()).unwrap_or(""));
    Json(json!({ "ok": true }))
}

async fn push_test(State(app): State<AppState>) -> Json<Value> {
    Json(json!({ "sent": push::send(&app, "SuperBot", "Notifications work.", "").await }))
}

// A Bot hands its screen to the user: `botctl handoff`. Waits for "Done".

async fn handoff(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Result<String, ApiError> {
    let bot = calling(caller)?;
    let text = v["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad("Say what you need"))?;
    let text: String = text.chars().take(300).collect();
    let wait = Duration::from_secs(9 * 60); // under the 10 minute max most harnesses allow a command
    Ok(match app.handoff(&bot, &text, wait).await {
        Some(answer) => format!("The user answered: {answer}"),
        None => "The user hasn't answered yet. Stop here and tell them in one line what you need. You'll get their answer as a new message.".into(),
    })
}

fn calling(caller: Option<Extension<Caller>>) -> Result<db::Bot, ApiError> {
    caller.map(|c| c.0.0).ok_or_else(|| bad("Only a Bot can call this"))
}

// Approvals

fn denied(why: &str) -> ApiError {
    ApiError(StatusCode::FORBIDDEN, why.into())
}

/// `botctl guard`: a harness asks before each tool call. 200 = run it.
async fn guard(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Result<&'static str, ApiError> {
    let bot = calling(caller)?;
    let tool = v["tool_name"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| bad("tool_name is required"))?;
    let wait = Duration::from_secs(30 * 60); // under GUARD_TIMEOUT
    app.check(&bot, tool, &v["tool_input"], wait).await.map_err(denied)?;
    Ok("ok")
}

/// `botctl approve`: a Bot asks about something the guard can't see, like a click.
async fn approve(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Result<&'static str, ApiError> {
    let bot = calling(caller)?;
    let text = v["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad("Say what will happen"))?;
    if bot.approvals != "off" {
        app.approve(&bot, "Bot's request", text, "", None, None, COMMAND_WAIT).await.map_err(denied)?;
    }
    Ok("Approved.")
}

/// Under the 10 minute max most harnesses allow a command.
const COMMAND_WAIT: Duration = Duration::from_secs(9 * 60);

async fn list_rules(State(app): State<AppState>) -> Json<Value> {
    Json(json!(app.db.rules()))
}

async fn add_rule(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let kind = v["kind"].as_str().filter(|k| ["ask", "allow"].contains(k)).ok_or_else(|| bad("Kind must be ask or allow"))?;
    let pattern = v["pattern"].as_str().map(str::trim).filter(|p| !p.is_empty() && p.len() <= 1000).ok_or_else(|| bad("Pattern is required"))?;
    app.db.add_rule(kind, pattern);
    Ok(Json(json!(app.db.rules())))
}

async fn delete_rule(State(app): State<AppState>, Path(id): Path<String>) -> Json<Value> {
    app.db.delete_rule(&id);
    Json(json!(app.db.rules()))
}

// Vault. Values go in; they never come out through the API.

async fn list_secrets(State(app): State<AppState>) -> Json<Value> {
    let list: Vec<Value> = app.db.secrets().into_iter().map(|(name, note)| json!({ "name": name, "note": note })).collect();
    Json(json!({ "on": app.vault.is_some(), "secrets": list }))
}

async fn set_secret(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let vault = app.vault.as_ref().ok_or_else(|| bad("The Vault is off. Set VAULT_KEY and restart."))?;
    let name = v["name"].as_str().map(str::trim).filter(|n| vault::valid_name(n)).ok_or_else(|| bad("Use a name like GITHUB_TOKEN"))?;
    // Shorter values can't be hidden from output without garbling it.
    let value = v["value"].as_str().map(str::trim).filter(|s| s.len() >= 6).ok_or_else(|| bad("The value needs at least 6 characters"))?;
    let note: String = v["note"].as_str().unwrap_or("").trim().replace('\n', " ").chars().take(200).collect();
    app.db.set_secret(name, &note, &vault.seal(name, value));
    Ok(list_secrets(State(app)).await)
}

async fn delete_secret(State(app): State<AppState>, Path(name): Path<String>) -> Json<Value> {
    app.db.delete_secret(&name);
    list_secrets(State(app)).await
}

/// `botctl secret run`: the server runs the command, so the Bot never holds the value.
async fn run_secret(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Result<String, ApiError> {
    let bot = calling(caller)?;
    let strings = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect::<Vec<_>>();
    let (names, cmd) = (strings("names"), strings("cmd"));
    if names.is_empty() || cmd.is_empty() {
        return Err(bad("names and cmd are required"));
    }
    let mut secrets = Vec::new();
    for n in &names {
        secrets.push((n.clone(), app.secret(n).ok_or_else(|| bad(format!("No secret named {n}. Run `botctl secrets` to list them.")))?));
    }
    let (tool, shown) = (format!("Use {}", names.join(", ")), cmd.join(" "));
    let rule = format!("{tool}: {}", json!(cmd)); // the exact words, not just how they look joined
    let known = app.db.rules().iter().any(|r| r.kind == "exact" && r.pattern == rule);
    if bot.approvals != "off" && !known {
        app.approve(&bot, &tool, &shown, "It uses a saved secret.", Some(("exact", vec![rule])), None, COMMAND_WAIT).await.map_err(denied)?;
    }
    let cwd = v["cwd"].as_str().map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or(app.cfg.workspace.clone());
    Ok(vault::run(&cmd, &cwd, app.bot_env(&bot.id).await, &secrets, COMMAND_WAIT).await)
}

// Apps: remote MCP servers every Bot can use

async fn list_apps(State(app): State<AppState>) -> Json<Value> {
    Json(json!(app.db.apps()))
}

async fn set_app(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let ok_name = |n: &&str| !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let name = v["name"].as_str().filter(ok_name).ok_or_else(|| bad("Use a short name in lowercase letters and digits, like notion"))?;
    if name == composio::NAME {
        return Err(bad("That name is taken. Add Composio with its key instead."));
    }
    let url = v["url"].as_str().map(str::trim).unwrap_or("");
    let url = reqwest::Url::parse(url).ok().filter(|u| ["http", "https"].contains(&u.scheme())).ok_or_else(|| bad("The address must start with https://"))?;
    let secret = v["secret"].as_str().filter(|s| !s.is_empty()).map(String::from);
    if let Some(s) = &secret {
        app.secret(s).ok_or_else(|| bad(format!("No Vault secret named {s}")))?;
        let local = url.host_str().is_some_and(|h| ["localhost", "127.0.0.1"].contains(&h));
        if url.scheme() != "https" && !local {
            return Err(bad("An app with a token needs an https:// address"));
        }
    }
    // A sign-in belongs to one address. Never send its token to another.
    if secret.is_some() || app.db.app(name).is_none_or(|a| a.url != url.as_str()) {
        oauth::forget(&app, name);
    }
    app.db.set_app(&connect::AppConn { name: name.into(), url: url.to_string(), secret, signed_in: false });
    Ok(list_apps(State(app)).await)
}

async fn delete_app(State(app): State<AppState>, Path(name): Path<String>) -> Json<Value> {
    app.db.delete_app(&name);
    oauth::forget(&app, &name);
    list_apps(State(app)).await
}

/// Starts a sign-in. The user's browser goes to the address it returns.
async fn app_login(State(app): State<AppState>, Path(name): Path<String>, h: HeaderMap) -> Res {
    let conn = app.db.app(&name).ok_or_else(|| not_found("App"))?;
    let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok()).ok_or_else(|| bad("Sign in from the web app"))?;
    let url = oauth::begin(&app, &conn, origin).await.map_err(bad)?;
    Ok(Json(json!({ "url": url })))
}

async fn app_signed_in(State(app): State<AppState>, q: Query) -> Response {
    let get = |k: &str| q.get(k).map_or("", String::as_str);
    let (code, text) = match (get("code"), get("state")) {
        ("", _) | (_, "") => (StatusCode::BAD_REQUEST, "The sign-in was cancelled.".into()),
        (code, state) => match oauth::finish(&app, code, state).await {
            Ok(name) => (StatusCode::OK, format!("Signed in to {name}. Your Bots can use it now.")),
            Err(e) => (StatusCode::BAD_REQUEST, e),
        },
    };
    notice(code, &text)
}

/// A small page for a browser that isn't logged in to SuperBot. `text` is not escaped.
fn notice(code: StatusCode, text: &str) -> Response {
    let html = page("login.html");
    let head = html.split("<body>").next().unwrap_or("");
    (code, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], format!("{head}<body><div class=\"login\"><h1>SuperBot</h1><p>{text}</p><a class=\"nb-btn primary\" href=\"/\">Back to SuperBot</a></div></body></html>")).into_response()
}

async fn list_directory() -> Json<Value> {
    Json(directory::APPS.iter().map(|a| json!({ "slug": a.name, "name": a.title, "about": a.about, "url": reqwest::Url::parse(a.url).map(String::from).unwrap_or_default() })).collect())
}

/// Adds an app from the list and starts its sign-in.
async fn add_from_directory(State(app): State<AppState>, Path(name): Path<String>, h: HeaderMap) -> Res {
    let entry = directory::find(&name).ok_or_else(|| not_found("App"))?;
    let new = match app.db.app(&name) {
        Some(a) if !directory::has(&name, &a.url) => return Err(bad(format!("You already have an app named {name}. Remove it first."))),
        Some(_) => false,
        None => {
            let _ = set_app(State(app.clone()), Json(json!({ "name": name, "url": entry.url }))).await?;
            true
        }
    };
    let started = app_login(State(app.clone()), Path(name.clone()), h).await;
    if started.is_err() && new {
        let _ = delete_app(State(app), Path(name)).await;
    }
    started
}

// Ready-made apps, through Composio

async fn hub(State(app): State<AppState>) -> Json<Value> {
    let problem = composio::refresh(&app).await.err();
    let mut v = composio::status(&app);
    v["error"] = json!(problem);
    Json(v)
}

async fn set_hub(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    composio::set_key(&app, &field(&v, "key")?).await.map_err(bad)?;
    Ok(Json(composio::status(&app)))
}

async fn delete_hub(State(app): State<AppState>) -> Json<Value> {
    composio::forget(&app).await;
    Json(composio::status(&app))
}


async fn hub_apps(State(app): State<AppState>, q: Query) -> Res {
    let search: String = q.get("q").map_or("", |s| s.trim()).chars().take(60).collect();
    Ok(Json(composio::catalogue(&app, &search).await.map_err(bad)?))
}

fn slug(s: &str) -> Result<&str, ApiError> {
    Some(s).filter(|s| composio::valid_slug(s)).ok_or_else(|| not_found("App"))
}

async fn connect_app(State(app): State<AppState>, Path(name): Path<String>, h: HeaderMap) -> Res {
    let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok()).ok_or_else(|| bad("Connect from the web app"))?;
    let url = composio::connect(&app, slug(&name)?, origin).await.map_err(bad)?;
    Ok(Json(json!({ "url": url })))
}

async fn disconnect_app(State(app): State<AppState>, Path(name): Path<String>) -> Res {
    composio::disconnect(&app, slug(&name)?).await.map_err(bad)?;
    Ok(Json(composio::status(&app)))
}

/// Composio sends the browser here afterwards. Only a message: the server asks Composio itself.
async fn app_connected(q: Query) -> Response {
    if q.get("status").is_none_or(|s| s == "success") {
        notice(StatusCode::OK, "All set. Your Bots can use the app in a few seconds.")
    } else {
        notice(StatusCode::BAD_REQUEST, "The app wasn't connected. Try again in Settings, Apps.")
    }
}

// Connections: Slack and the user's mailbox

async fn connections(State(app): State<AppState>) -> Json<Value> {
    Json(json!({
        "slack": slack::config(&app), "slackStatus": app.link("slack"),
        "mail": mail::mailbox(&app), "mailStatus": app.link("mail"),
    }))
}

/// A required text field, one line.
fn field(v: &Value, k: &str) -> Result<String, ApiError> {
    v[k].as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 200 && !s.contains(['\r', '\n'])).map(String::from).ok_or_else(|| bad(format!("{k} is required")))
}

async fn set_connection(State(app): State<AppState>, Path(name): Path<String>, Json(v): Json<Value>) -> Res {
    match name.as_str() {
        "slack" => set_slack(&app, &v).await?,
        "mail" => set_mail(&app, &v).await?,
        _ => return Err(not_found("Connection")),
    }
    Ok(connections(State(app)).await)
}

async fn set_slack(app: &AppState, v: &Value) -> Result<(), ApiError> {
    let s = slack::Slack { bot: field(v, "bot")?, member: field(v, "member")?, bot_token: field(v, "bot_token")?, app_token: field(v, "app_token")? };
    need_bot(app, &s.bot)?;
    if !s.member.starts_with(['U', 'W']) || !s.member.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(bad("The member ID looks like U012AB3CD. In Slack: your profile, the three dots, Copy member ID."));
    }
    slack::check(app, &s).await.map_err(bad)?;
    app.db.set_value("slack", &json!(s).to_string());
    app.set_link("slack", "Connecting");
    app.slack_changed.notify_one();
    Ok(())
}

async fn set_mail(app: &AppState, v: &Value) -> Result<(), ApiError> {
    let m = mail::Mailbox { host: field(v, "host")?, user: field(v, "user")?, secret: field(v, "secret")? };
    let password = app.secret(&m.secret).ok_or_else(|| bad(format!("No Vault secret named {}", m.secret)))?;
    let mut s = mail::connect(&m, &password).await.map_err(bad)?;
    let _ = s.logout().await;
    app.db.set_value("mail", &json!(m).to_string());
    app.set_link("mail", "Connected");
    app.mail_changed.notify_one();
    Ok(())
}

async fn delete_connection(State(app): State<AppState>, Path(name): Path<String>) -> Json<Value> {
    if name == "slack" {
        app.db.delete_value("slack");
        app.slack_changed.notify_one();
    } else if name == "mail" {
        app.db.delete_value("mail");
        app.db.delete_value("mail_seen");
    }
    connections(State(app)).await
}

// Skills

async fn list_skills(State(app): State<AppState>) -> Json<Value> {
    Json(app.skills().into_iter().map(|(name, about)| json!({ "name": name, "about": about })).collect())
}

/// A skill's folder. Only names from the real list, so a path can't escape.
fn skill_dir(app: &App, name: &str) -> Result<PathBuf, ApiError> {
    app.skills().iter().find(|(n, _)| n == name).map(|(n, _)| app.skills_dir().join(n)).ok_or_else(|| not_found("Skill"))
}

async fn read_skill(State(app): State<AppState>, Path(name): Path<String>) -> Res {
    let text = std::fs::read_to_string(skill_dir(&app, &name)?.join("SKILL.md")).unwrap_or_default();
    Ok(Json(json!({ "name": name, "text": text })))
}

async fn delete_skill(State(app): State<AppState>, Path(name): Path<String>) -> Res {
    std::fs::remove_dir_all(skill_dir(&app, &name)?).map_err(|e| bad(e.to_string()))?;
    Ok(list_skills(State(app)).await)
}

// Routines

async fn list_routines(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    need_bot(&app, &id)?;
    Ok(Json(json!(app.db.routines(Some(&id)))))
}

async fn create_routine(State(app): State<AppState>, Path(id): Path<String>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Res<(StatusCode, Json<Value>)> {
    need_bot(&app, &id)?;
    let field = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    if let Some(from) = field("mailFrom") {
        let (Some(name), Some(instruction), subject) = (field("name"), field("instruction"), field("mailSubject").unwrap_or("")) else {
            return Err(bad("name and instruction are required"));
        };
        if mail::mailbox(&app).is_none() {
            return Err(bad("No mailbox is connected. The user can connect one in Settings, under Connections."));
        }
        // It lets the Bot read these emails from now on.
        if let Some(Extension(Caller(bot))) = caller.filter(|c| c.0.0.approvals != "off") {
            let about = if subject.is_empty() { String::new() } else { format!("\nSubject contains: {subject}") };
            let detail = format!("From: {from}{about}\nThen: {instruction}");
            app.approve(&bot, "New email routine", &detail, "It gets a copy of every email that matches.", None, None, COMMAND_WAIT).await.map_err(denied)?;
        }
        let r = app.db.add_mail_routine(&id, name, instruction, from, subject);
        app.mail_changed.notify_one();
        return Ok((StatusCode::CREATED, Json(json!(r))));
    }
    let webhook = v["webhook"] == json!(true);
    let cron_expr = if webhook { Some("") } else { field("cron") };
    let (Some(name), Some(cron_expr), Some(instruction)) = (field("name"), cron_expr, field("instruction")) else {
        return Err(bad("name, cron, and instruction are required"));
    };
    if !webhook {
        cron::parse(cron_expr).map_err(bad)?;
    }
    let key: Option<String> = webhook.then(|| random_bytes(24).iter().map(|b| format!("{b:02x}")).collect());
    Ok((StatusCode::CREATED, Json(json!(app.db.add_routine(&id, name, cron_expr, instruction, key.as_deref())))))
}

/// `botctl routine suggest`: a card the user can add with one tap. The Bot doesn't wait for it.
async fn suggest(State(app): State<AppState>, caller: Option<Extension<Caller>>, Json(v): Json<Value>) -> Res {
    let bot = calling(caller)?;
    let field = |k: &str, max: usize| v[k].as_str().map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= max);
    let (Some(name), Some(cron_expr), Some(instruction)) = (field("name", 100), field("cron", 100), field("instruction", 4000)) else {
        return Err(bad("name, cron, and instruction are required"));
    };
    cron::parse(cron_expr).map_err(bad)?;
    let same = |n: &str| n.eq_ignore_ascii_case(name);
    if app.db.routines(Some(&bot.id)).iter().any(|r| same(&r.name)) {
        return Err(bad("You already have a routine with that name"));
    }
    if app.db.turned_down(&bot.id).iter().any(|n| same(n)) {
        return Err(bad("The user turned this down before"));
    }
    if app.db.messages(&bot.id, i64::MAX, 30).iter().any(|m| m.question.as_ref().is_some_and(|q| q["routine"].is_object() && q["picked"].is_null())) {
        return Err(bad("The user hasn't answered your last suggestion yet"));
    }
    let q = json!({ "title": "Add this routine?", "options": ["Add", "Dismiss"], "routine": { "name": name, "cron": cron_expr, "instruction": instruction } });
    let m = app.db.add_message(&bot.id, "bot", "", Some(&q), false, None);
    app.db.update_bot(&bot.id, BotPatch { unread: Some(true), ..Default::default() });
    app.push_message(&m);
    Ok(Json(json!({ "ok": true })))
}

async fn update_routine(State(app): State<AppState>, Path(id): Path<String>, Json(v): Json<Value>) -> Res {
    let r = app.db.routine(&id).ok_or_else(|| not_found("Routine"))?;
    let cron_expr = v["cron"].as_str();
    if (r.webhook || r.mail_from.is_some()) && cron_expr.is_some() {
        return Err(bad("This routine has no schedule. Make a new routine instead."));
    }
    if let Some(c) = cron_expr {
        cron::parse(c).map_err(bad)?;
    }
    app.db.update_routine(&id, v["name"].as_str(), cron_expr, v["instruction"].as_str(), v["enabled"].as_bool());
    Ok(Json(json!(app.db.routine(&id))))
}

async fn run_routine(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    app.fire(&app.db.routine(&id).ok_or_else(|| not_found("Routine"))?, None, true);
    Ok(Json(json!({ "ok": true })))
}

/// The address and key to give the outside service. User only.
async fn routine_hook(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    let r = app.db.routine(&id).ok_or_else(|| not_found("Routine"))?;
    let key = r.hook_key.ok_or_else(|| not_found("Webhook"))?;
    Ok(Json(json!({ "path": format!("/hooks/{id}"), "key": key })))
}

async fn delete_routine(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    app.db.routine(&id).ok_or_else(|| not_found("Routine"))?;
    app.db.delete_routine(&id);
    Ok(Json(json!({ "ok": true })))
}
