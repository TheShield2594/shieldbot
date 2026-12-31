//! Each Bot's screen: a virtual display (Xvfb) with a window manager (Openbox) and
//! its own D-Bus session (agent-desktop reads apps through it), streamed to the web
//! app by voxl. Started on first use, stopped when idle. Off when Xvfb isn't installed.
//! A screen is a work surface, not a security boundary: every Bot runs as one user.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

pub struct Screens {
    max: u16,
    idle: Duration,
    /// Display numbers are base+slot; voxl ports are 6800+base+slot (6901, 6902, ...).
    base: u16,
    size: String,
    run_dir: PathBuf,
    live: Mutex<HashMap<String, Screen>>,
}

struct Screen {
    slot: u16,
    token: String,
    used: Instant,
    procs: Vec<Child>,
}

/// What a Bot run and the web app need to reach a screen.
pub struct Info {
    pub display: String,
    pub bus: String,
    pub port: u16,
    pub token: String,
}

pub fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn()
}

/// The agent-browser session that belongs to a Bot.
pub fn browser_session(bot_id: &str) -> String {
    format!("bot-{bot_id}")
}

impl Screens {
    pub fn from_env(run_dir: PathBuf) -> Option<Screens> {
        let num = |k: &str, d: u64| crate::env(k, &d.to_string()).parse::<u64>().unwrap_or(d);
        if crate::env("SCREENS", "on") == "off" || !on_path("Xvfb") || !on_path("openbox") {
            return None;
        }
        std::fs::create_dir_all(&run_dir).ok()?;
        Some(Screens {
            max: num("MAX_SCREENS", 3).clamp(1, 50) as u16,
            idle: Duration::from_secs(60 * num("SCREEN_IDLE_MINUTES", 10)),
            base: num("SCREEN_BASE", 100).clamp(1, 1000) as u16,
            size: crate::env("SCREEN_SIZE", "1280x800"),
            run_dir,
            live: Mutex::default(),
        })
    }

    /// Whether a live view may be on this local port.
    pub fn owns_port(&self, port: u16) -> bool {
        (1..=self.max).any(|slot| port == 6800 + self.base + slot)
    }

    fn info(&self, s: &Screen) -> Info {
        let n = self.base + s.slot;
        Info {
            display: format!(":{n}"),
            bus: format!("unix:path={}", self.run_dir.join(format!("bus-{n}")).display()),
            port: 6800 + n,
            token: s.token.clone(),
        }
    }

    /// The Bot's screen, started if needed. When all are in use, the least recently
    /// used screen of a Bot that isn't working is stopped. None if none can be.
    pub async fn ensure(&self, bot_id: &str, busy: impl Fn(&str) -> bool) -> Option<Info> {
        let mut live = self.live.lock().await;
        if let Some(s) = live.get_mut(bot_id) {
            if s.procs.iter_mut().all(|c| matches!(c.try_wait(), Ok(None))) {
                s.used = Instant::now();
                return Some(self.info(s));
            }
            let s = live.remove(bot_id).unwrap(); // something crashed: start over
            stop(bot_id, s).await;
        }
        if live.len() >= self.max as usize {
            let victim = live.iter().filter(|(id, _)| !busy(id)).min_by_key(|(_, s)| s.used).map(|(id, _)| id.clone())?;
            let s = live.remove(&victim).unwrap();
            stop(&victim, s).await;
        }
        let slot = (1..=self.max).find(|n| live.values().all(|s| s.slot != *n))?;
        match self.start(slot).await {
            Ok(s) => {
                let info = self.info(&s);
                live.insert(bot_id.to_string(), s);
                Some(info)
            }
            Err(e) => {
                eprintln!("Screen {slot} failed to start: {e}");
                None
            }
        }
    }

    async fn start(&self, slot: u16) -> std::io::Result<Screen> {
        let token: String = crate::random_bytes(16).iter().map(|x| format!("{x:02x}")).collect();
        let mut s = Screen { slot, token, used: Instant::now(), procs: Vec::new() };
        let Info { display, bus, port, .. } = self.info(&s);
        let n = self.base + slot;

        // Leftovers from a crash would stop Xvfb from starting.
        let sock = PathBuf::from(format!("/tmp/.X11-unix/X{n}"));
        let _ = std::fs::remove_file(format!("/tmp/.X{n}-lock"));
        let _ = std::fs::remove_file(&sock);
        s.procs.push(spawn(Command::new("Xvfb").args([&display, "-screen", "0", &format!("{}x24", self.size), "-nolisten", "tcp"]))?);
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !sock.exists() {
            return Err(std::io::Error::other("Xvfb didn't open its display"));
        }

        let bus_path = self.run_dir.join(format!("bus-{n}"));
        let _ = std::fs::remove_file(&bus_path);
        s.procs.push(spawn(Command::new("dbus-daemon").args(["--session", "--nofork", &format!("--address={bus}")]))?);
        s.procs.push(spawn(Command::new("openbox").env("DISPLAY", &display).env("DBUS_SESSION_BUS_ADDRESS", &bus))?);
        if on_path("voxl") {
            // voxl's own token login guards the stream; the proxy in front adds HTTPS.
            s.procs.push(spawn(
                Command::new("voxl")
                    .args(["--addr", "127.0.0.1", "--port", &port.to_string(), "--allowed-hosts", "*"])
                    .args(["--audio-enabled", "false", "--file-transfers", "none", "--enable-clipboard", "true"])
                    .env("DISPLAY", &display)
                    .env("VOXL_PASSWORD", &s.token),
            )?);
        }
        Ok(s)
    }

    /// Stops screens that nobody used for a while.
    pub async fn reap(&self, busy: impl Fn(&str) -> bool) {
        let mut live = self.live.lock().await;
        let idle: Vec<String> =
            live.iter().filter(|(id, s)| !busy(id) && s.used.elapsed() > self.idle).map(|(id, _)| id.clone()).collect();
        for id in idle {
            let s = live.remove(&id).unwrap();
            stop(&id, s).await;
        }
    }

    pub async fn remove(&self, bot_id: &str) {
        let s = self.live.lock().await.remove(bot_id);
        if let Some(s) = s {
            stop(bot_id, s).await;
        }
    }
}

/// Closes the Bot's browser cleanly (so its profile saves), then kills the screen.
async fn stop(bot_id: &str, s: Screen) {
    if on_path("agent-browser") {
        let close = Command::new("agent-browser").args(["--session", &browser_session(bot_id), "close"]).stdin(Stdio::null()).output();
        let _ = tokio::time::timeout(Duration::from_secs(10), close).await;
    }
    drop(s); // kill_on_drop stops Xvfb, D-Bus, Openbox, and voxl
}

/// Chromium won't open a profile that another computer has locked. After a Docker
/// rebuild that other computer is the old container, which is gone.
fn clear_old_lock(profile: &Path) {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let lock = std::fs::read_link(profile.join("SingletonLock")).unwrap_or_default(); // -> <hostname>-<pid>
    let Some((locked_by, _)) = lock.to_str().and_then(|l| l.rsplit_once('-')) else { return };
    if !host.is_empty() && locked_by != host.trim() {
        for f in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
            let _ = std::fs::remove_file(profile.join(f));
        }
    }
}

/// Environment for a Bot's harness, so its tools draw on its own screen and keep
/// their own browser profile (sign-ins persist).
pub fn bot_env(info: &Info, bot_id: &str, bot_dir: &Path) -> HashMap<String, String> {
    let profile = bot_dir.join("browser");
    clear_old_lock(&profile);
    HashMap::from([
        ("DISPLAY".into(), info.display.clone()),
        ("DBUS_SESSION_BUS_ADDRESS".into(), info.bus.clone()),
        ("AGENT_BROWSER_SESSION".into(), browser_session(bot_id)),
        ("AGENT_BROWSER_PROFILE".into(), profile.display().to_string()),
        ("AGENT_BROWSER_HEADED".into(), "1".into()),
        ("AGENT_BROWSER_NO_XVFB".into(), "1".into()),
        ("AGENT_BROWSER_ARGS".into(), "--start-maximized".into()),
        // Lets agent-desktop read GTK, Qt, and Chromium apps on this screen.
        ("QT_ACCESSIBILITY".into(), "1".into()),
        ("ACCESSIBILITY_ENABLED".into(), "1".into()),
    ])
}

/// `/screen/<port>/...`: passes the live view through, WebSocket included, so one
/// address serves everything.
pub async fn proxy(mut req: axum::extract::Request, port: u16) -> Result<axum::response::Response, String> {
    use axum::http::{header, uri::PathAndQuery, Uri, Version};
    use hyper_util::rt::TokioIo;
    let full = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default();
    let rest = full.strip_prefix(&format!("/screen/{port}")).filter(|r| r.starts_with('/')).unwrap_or("/");
    *req.uri_mut() = Uri::from(rest.parse::<PathAndQuery>().map_err(|e| e.to_string())?);
    *req.version_mut() = Version::HTTP_11;
    // The live view has its own token. It doesn't need the user's login.
    req.headers_mut().remove(header::COOKIE);
    req.headers_mut().remove(header::AUTHORIZATION);
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(|_| "The screen isn't running")?;
    let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|e| e.to_string())?;
    tokio::spawn(conn.with_upgrades());
    let browser = hyper::upgrade::on(&mut req);
    let mut res = send.send_request(req).await.map_err(|e| e.to_string())?;
    if res.status() == axum::http::StatusCode::SWITCHING_PROTOCOLS {
        let screen = hyper::upgrade::on(&mut res);
        tokio::spawn(async move {
            if let (Ok(a), Ok(b)) = tokio::join!(browser, screen) {
                let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    }
    Ok(res.map(axum::body::Body::new))
}
