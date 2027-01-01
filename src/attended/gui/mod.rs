//! Local owner controls only. Never accept shell input from the browser.
use super::{Host, pair};
use crate::{discovery, privilege};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Request, Response, Server};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    State,
    Checkup,
    Exit,
    Start {
        ip: Ipv4Addr,
        minutes: u64,
        announce: bool,
    },
    Stop,
    Pair {
        code: String,
    },
    LogDecision {
        id: usize,
        share: bool,
    },
    Pause,
    Resume,
    Review,
    AllowAi,
    DenyAi,
    Readonly,
    Cancel {
        id: usize,
    },
    Deny {
        ticket: u32,
    },
    Approve {
        ticket: u32,
        phrase: String,
    },
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    state: Mutex<Value>,
}

struct LocalCheck {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<Value>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl LocalCheck {
    fn start() -> Self {
        use crate::diagnostics::{inspect, report::offline};
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(json!({"phase":"offline"})));
        let view = state.clone();
        let flag = stop.clone();
        let worker = thread::spawn(move || {
            let result = offline::collect(&|| flag.load(Ordering::Acquire), |i, kind| {
                *view.lock().unwrap() =
                    json!({"phase":"offline","kind":kind,"index":i+1,"total":offline::KINDS.len()});
            });
            *view.lock().unwrap() = match result {
                Ok(text) => json!({"phase":"offline","preview":text}),
                Err(e) => json!({"phase":"offline","failure":inspect::reason(&e)}),
            };
        });
        Self {
            stop,
            state,
            worker: Some(worker),
        }
    }
}

impl Drop for LocalCheck {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Run {
    shared: Arc<Shared>,
    decision: mpsc::SyncSender<bool>,
    input: mpsc::SyncSender<String>,
    worker: Option<thread::JoinHandle<&'static str>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.decision.try_send(false);
        let _ = self.input.try_send("close".into());
        if let Some(socket) = self.shared.socket.lock().unwrap().take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Run {
    fn start(ip: Ipv4Addr, minutes: u64, announce: bool, admin: bool) -> io::Result<Self> {
        let listener = TcpListener::bind((ip, 0))?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared::default());
        *shared.state.lock().unwrap() =
            json!({"phase":"waiting","address":address,"announce":announce});
        let view = shared.clone();
        let (decision, answer) = mpsc::sync_channel(1);
        let (input, rx) = mpsc::sync_channel(8);
        let worker = thread::spawn(move || {
            let mut outcome = "connection_failed";
            let serve = || -> io::Result<()> {
                let (socket, peer) = discovery::accept(
                    &listener,
                    announce.then_some(discovery::Kind::Session),
                    || view.stop.load(Ordering::Acquire),
                )?;
                drop(listener);
                *view.socket.lock().unwrap() = Some(socket.try_clone()?);
                if view.stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                let show = |state| *view.state.lock().unwrap() = state;
                show(json!({"phase":"connecting","peer":peer}));
                let session = pair(socket, false, |code| {
                    show(json!({"phase":"pairing","peer":peer,"code":code}));
                    match answer.recv_timeout(Duration::from_secs(60)) {
                        Ok(true) => {
                            outcome = "unconfirmed";
                            show(json!({"phase":"connecting","peer":peer}));
                            true
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            outcome = "pair_timeout";
                            false
                        }
                        _ => {
                            outcome = "declined";
                            false
                        }
                    }
                })?;
                outcome = "disconnected";
                let mut host = Host::new(Duration::from_secs(minutes * 60), admin);
                host.serve(session, rx, |h| {
                    show(json!({"phase":"active","peer":peer,"status":h.status()}))
                })?;
                outcome = if Instant::now() >= host.expires {
                    "expired"
                } else {
                    "peer_closed"
                };
                Ok(())
            };
            if let Err(e) = serve() {
                if e.kind() == io::ErrorKind::PermissionDenied && outcome == "connection_failed" {
                    outcome = "permission_denied";
                }
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) && outcome == "unconfirmed"
                {
                    outcome = "pair_timeout";
                }
                eprintln!("Session ended ({})", e.kind());
            }
            outcome
        });
        Ok(Self {
            shared,
            decision,
            input,
            worker: Some(worker),
        })
    }

    fn control(&self, action: Action) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        if let Action::Pair { code } = action {
            if state["phase"] != "pairing" || state["code"] != code {
                return false;
            }
            state["phase"] = json!("connecting");
            return self.decision.try_send(true).is_ok();
        }
        if state["phase"] != "active" {
            return false;
        }
        let review = &state["status"]["review"];
        let pending = &review["pending"];
        let line = match action {
            Action::LogDecision { id, share } if state["status"]["log_request"]["id"] == id => {
                if share {
                    format!("SHARE {id}")
                } else {
                    format!("denylogs {id}")
                }
            }
            Action::Pause => "pause".into(),
            Action::Resume => "resume".into(),
            Action::AllowAi
                if state["status"]["managed"] == true && state["status"]["paused"] == false =>
            {
                "ALLOW AI".into()
            }
            Action::DenyAi if state["status"]["managed"] == true => "denyai".into(),
            Action::Review if state["status"]["managed"] == false => "review".into(),
            Action::Readonly => "readonly".into(),
            Action::Cancel { id } => format!("cancel {id}"),
            Action::Deny { ticket } if pending["ticket"] == ticket => format!("deny {ticket}"),
            Action::Approve { ticket, phrase }
                if pending["ticket"] == ticket && pending["waiting_for"] == "owner" =>
            {
                let keyword = if review["admin"] == true {
                    "RUN ADMIN"
                } else {
                    "RUN"
                };
                let expected = format!("{keyword} {ticket}");
                if phrase != expected {
                    return false;
                }
                expected
            }
            _ => return false,
        };
        self.input.try_send(line).is_ok()
    }
}

fn header<'a>(req: &'a Request, key: &'static str) -> Option<&'a str> {
    let mut fields = req.headers().iter().filter(|h| h.field.equiv(key));
    let first = fields.next()?;
    fields.next().is_none().then(|| first.value.as_str())
}

fn respond(req: Request, status: u16, mime: &str, body: &str) {
    let mut response = Response::from_string(body).with_status_code(status);
    for (key, value) in [
        ("Content-Type", mime),
        ("Cache-Control", "no-store"),
        ("Referrer-Policy", "no-referrer"),
        ("X-Content-Type-Options", "nosniff"),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    ] {
        response.add_header(Header::from_bytes(key, value).unwrap());
    }
    let _ = req.respond(response);
}

fn open(url: &str) {
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new(
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default())
            .join(r"explorer.exe"),
    );
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/open");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = Command::new("xdg-open");
    if let Ok(mut child) = cmd.arg(url).spawn() {
        thread::spawn(move || child.wait());
    }
}

// Interface names are hints only. Keep every eligible address selectable.
fn rank(name: &str, up: bool, p2p: bool, link_local: bool) -> u8 {
    let lower = name.to_lowercase();
    let virtual_adapter = p2p
        || [
            "tailscale",
            "utun",
            "tun",
            "tap",
            "wg",
            "bridge",
            "br-",
            "awdl",
            "llw",
            "docker",
            "veth",
            "vethernet",
            "virbr",
            "vmnet",
            "vbox",
            "vmware",
            "virtualbox",
            "zerotier",
            "vpn",
            "hamachi",
            "wireguard",
            "wsl",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    if !up {
        3
    } else if virtual_adapter {
        2
    } else if link_local {
        1
    } else {
        0
    }
}

#[test]
fn prefer_active_lan_to_virtual_or_disconnected_interfaces() {
    for name in ["en0", "Ethernet", "Wi-Fi", "wlan0"] {
        assert_eq!(rank(name, true, false, false), 0);
    }
    for name in [
        "utun3",
        "tailscale0",
        "vEthernet (WSL)",
        "docker0",
        "VMware Network Adapter",
    ] {
        assert!(rank(name, true, false, false) > rank("en1", true, false, true));
    }
    assert!(rank("en0", false, false, false) > rank("en1", true, false, false));
    assert!(rank("en0", true, true, false) > 0);
}

pub fn run(no_open: bool) -> io::Result<()> {
    let admin = privilege::elevated()?;
    let mut interfaces = vec![];
    for item in if_addrs::get_if_addrs().unwrap_or_default() {
        if let std::net::IpAddr::V4(ip) = item.ip()
            && (ip.is_private() || ip.is_link_local())
        {
            let priority = rank(
                &item.name,
                item.is_oper_up(),
                item.is_p2p,
                ip.is_link_local(),
            );
            interfaces.push((ip, item.name, priority));
        }
    }
    interfaces.sort_by_key(|item| item.2);
    interfaces.push((Ipv4Addr::LOCALHOST, String::new(), 4));
    let machine = json!({"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"version":env!("CARGO_PKG_VERSION"),"threads":thread::available_parallelism().ok().map(|n|n.get())});
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let host = listener.local_addr()?.to_string();
    let origin = format!("http://{host}");
    let server = Server::from_listener(listener, None).map_err(io::Error::other)?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let secret: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let auth = format!("Bearer {secret}");
    let url = format!("{origin}/#{secret}");
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Release)).map_err(io::Error::other)?;
    eprintln!("Open {url}\nKeep this terminal open. Never share this link.");
    if !no_open {
        open(&url)
    }
    let mut deadline = Instant::now() + Duration::from_secs(120);
    let mut run: Option<Run> = None;
    let mut local: Option<LocalCheck> = None;
    let mut generation = 0u64;
    let mut reason = "ready";
    while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
        let Some(req) = server.recv_timeout(Duration::from_millis(200))? else {
            continue;
        };
        if header(&req, "Host") != Some(&host) {
            respond(req, 403, "text/plain", "Forbidden");
            continue;
        }
        if req.method() == &Method::Get {
            match req.url() {
                "/" => respond(
                    req,
                    200,
                    "text/html; charset=utf-8",
                    include_str!("index.html"),
                ),
                "/app.js" => respond(
                    req,
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("app.js"),
                ),
                "/style.css" => respond(
                    req,
                    200,
                    "text/css; charset=utf-8",
                    include_str!("style.css"),
                ),
                _ => respond(req, 404, "text/plain", "Not found"),
            }
            continue;
        }
        if req.method() != &Method::Post
            || req.url() != "/api"
            || header(&req, "Origin") != Some(&origin)
            || header(&req, "Authorization") != Some(&auth)
        {
            respond(req, 403, "text/plain", "Forbidden");
            continue;
        }
        let Some(action) = header(&req, "X-MendLAN")
            .filter(|s| s.len() <= 512)
            .and_then(|s| serde_json::from_str::<Action>(s).ok())
        else {
            respond(req, 400, "text/plain", "Invalid action");
            continue;
        };
        deadline = Instant::now() + Duration::from_secs(15);
        if run
            .as_ref()
            .is_some_and(|r| r.worker.as_ref().unwrap().is_finished())
        {
            let mut finished = run.take().unwrap();
            reason = finished
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap_or("disconnected");
        }
        let valid = match action {
            Action::State => true,
            Action::Exit => {
                respond(req, 200, "application/json", "{}");
                break;
            }
            _ if header(&req, "X-Session") != Some(&generation.to_string()) => false,
            Action::Checkup if run.is_none() && local.is_none() => {
                local = Some(LocalCheck::start());
                generation += 1;
                true
            }
            Action::Stop if local.is_some() => {
                local = None;
                generation += 1;
                reason = "ready";
                true
            }
            Action::Start {
                ip,
                minutes,
                announce,
            } if run.is_none()
                && local.is_none()
                && (1..=120).contains(&minutes)
                && interfaces.iter().any(|i| i.0 == ip) =>
            {
                match Run::start(ip, minutes, announce, admin) {
                    Ok(r) => {
                        run = Some(r);
                        generation += 1;
                        true
                    }
                    Err(e) => {
                        reason = if e.kind() == io::ErrorKind::PermissionDenied {
                            "permission_denied"
                        } else {
                            "listen_failed"
                        };
                        false
                    }
                }
            }
            Action::Stop if run.is_some() => {
                let stopped = run.take().unwrap();
                reason = match stopped.shared.state.lock().unwrap()["phase"].as_str() {
                    Some("pairing") => "declined",
                    Some("active") => "owner_closed",
                    _ => "cancelled",
                };
                true
            }
            other => run.as_ref().is_some_and(|r| r.control(other)),
        };
        let state = run
            .as_ref()
            .map(|r| r.shared.state.lock().unwrap().clone())
            .or_else(|| local.as_ref().map(|r| r.state.lock().unwrap().clone()))
            .unwrap_or_else(|| json!({"phase":"idle","reason":reason}));
        let body = json!({"ok":valid,"session":generation,"admin":admin,"interfaces":interfaces,"machine":machine,"state":state});
        respond(req, 200, "application/json", &body.to_string());
    }
    Ok(())
}
