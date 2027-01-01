//! One foreground pairing. Each request doubles as a heartbeat, even while idle.
mod checkup;
pub(crate) mod export;
pub mod gui;
mod logs;
pub mod manager;
pub mod mcp;
mod review;
mod tasks;
use crate::diagnostics::inspect::{Topic, inspect};
use crate::{approve, diagnostics, jobs, listen_with, privilege};
use clap::{Parser, ValueEnum};
use mendlan::session::{Purpose, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use tasks::Tasks;

// An absent revision is the pre-1.0 layout. New optional features stay opt-in.
const PROTOCOL: u64 = 1;
const POLL: Duration = Duration::from_millis(200);
const SILENCE: Duration = Duration::from_secs(8);

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
enum Request {
    Poll,
    Manage,
    Monitor { plan: diagnostics::monitor::Plan },
    Logs { query: diagnostics::logs::Query },
    Status,
    Close,
    Diagnose { hours: u16 },
    Inspect { topic: Topic },
    Cancel { id: usize },
    Propose { line: String },
    Confirm { ticket: u32, admin: bool },
}

fn input() -> Receiver<String> {
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

fn pair(
    socket: TcpStream,
    client: bool,
    approve: impl FnOnce(&str) -> bool,
) -> io::Result<Session> {
    let session = Session::pair_for(socket, client, Purpose::Attended, approve)?;
    session.set_timeout(SILENCE)?;
    Ok(session)
}

struct Host {
    expires: Instant,
    paused: bool,
    managed: bool,
    ai_allowed: bool,
    revocation: u64,
    tasks: Tasks,
    review: review::Review,
    grant: Option<logs::Grant>,
}

impl Host {
    fn new(lifetime: Duration, admin: bool) -> Self {
        Self {
            expires: Instant::now() + lifetime,
            paused: false,
            managed: false,
            ai_allowed: false,
            revocation: 0,
            tasks: Tasks::default(),
            review: review::Review::new(admin),
            grant: None,
        }
    }

    fn owner(&mut self, line: &str) -> bool {
        match line.trim() {
            "ALLOW AI" if self.managed && !self.paused => self.ai_allowed = true,
            "denyai" | "readonly" if self.managed => {
                self.ai_allowed = false;
                self.revocation += 1;
                self.tasks.cancel_all();
            }
            "pause" => {
                self.paused = true;
                self.ai_allowed = false;
                self.revocation += 1;
                self.review.revoke();
                self.grant = None;
                self.tasks.cancel_all();
            }
            "resume" => self.paused = false,
            "review" if !self.paused && !self.managed => self.review.enabled = true,
            "readonly" => {
                self.review.revoke();
                self.grant = None;
                self.tasks.cancel_commands();
            }
            "status" | "jobs" => (),
            "close" => return false,
            _ if self.decide_logs(line.trim()) || self.review.owner(line.trim()) => (),
            _ => match parse(line) {
                Some(Request::Cancel { id }) if self.cancel(id) => (),
                _ => eprintln!(
                    "Owner: pause | resume | review | readonly | cancel ID | status | close"
                ),
            },
        }
        eprintln!("Local: {}", self.status());
        true
    }

    fn status(&self) -> Value {
        json!({"event":"status","managed":self.managed,"ai_allowed":self.ai_allowed,"revocation":self.revocation,"protocol":PROTOCOL,"version":env!("CARGO_PKG_VERSION"),"monitor":true,"logs":true,"log_levels":true,"log_cursor":true,"device_links":cfg!(windows),"log_request":self.log_status(),"inspect":Topic::value_variants(),"paused":self.paused,"review":self.review.status(),"tasks":self.tasks.status(),"remaining_seconds":self.expires.saturating_duration_since(Instant::now()).as_secs()})
    }

    fn handle(&mut self, req: Request) -> Value {
        match req {
            Request::Cancel { id } if self.cancel(id) => {
                json!({"event":"cancelling","id":id})
            }
            Request::Cancel { id } => json!({"event":"rejected","reason":"not_running","id":id}),
            Request::Manage if !self.managed && self.tasks.status().is_empty() => {
                self.managed = true;
                self.review.revoke();
                eprintln!(
                    "Read-only tool session. AI access is OFF. Only after agreeing on the AI provider and sharing this session's filtered results, including cached data, type ALLOW AI. Type denyai to revoke, cancel work and clear cached results."
                );
                json!({"event":"managed"})
            }
            Request::Propose { .. } | Request::Confirm { .. } if self.managed => {
                json!({"event":"rejected","reason":"unsupported"})
            }
            Request::Logs { ref query } if self.managed && query.messages => {
                json!({"event":"rejected","reason":"unsupported"})
            }
            _ if self.paused => json!({"event":"rejected","reason":"paused"}),
            Request::Monitor { plan } => {
                if !plan.valid() {
                    return json!({"event":"rejected","reason":"invalid_monitor"});
                }
                eprintln!(
                    "Read-only monitoring requested for {} s, every {} s",
                    plan.duration, plan.interval
                );
                self.tasks
                    .start("monitor", self.expires, move |cancel| plan.run(cancel))
            }
            Request::Logs { query } => self.logs(query),
            Request::Propose { line } => self.review.propose(line),
            Request::Confirm { ticket, admin } => {
                let Some(line) = self.review.confirm(ticket, admin) else {
                    return json!({"event":"rejected","reason":"not_approved","ticket":ticket});
                };
                self.tasks.start("command", self.expires, move |cancel| {
                    jobs::attended(&line, cancel)
                })
            }
            Request::Inspect { topic } => {
                let kind = topic.name();
                eprintln!("Read-only inspection requested ({kind})");
                self.tasks
                    .start(kind, self.expires, move |cancel| inspect(topic, &cancel))
            }
            Request::Diagnose { hours } if (1..=720).contains(&hours) => {
                eprintln!("Read-only diagnosis requested ({hours} h)");
                self.tasks.start("diagnose", self.expires, move |cancel| {
                    diagnostics::collect_until(hours, cancel)?.redacted()
                })
            }
            _ => json!({"event":"rejected","reason":"invalid_request"}),
        }
    }

    fn serve(
        &mut self,
        mut session: Session,
        input: Receiver<String>,
        mut observe: impl FnMut(&Self),
    ) -> io::Result<()> {
        // Keep the one-request/one-response wire format. A blocked socket must
        // never own the local controls or the task cancellation flags.
        let interrupt = session.interrupt_handle()?;
        let (send_request, requests) = mpsc::sync_channel(1);
        let (replies, read_reply) = mpsc::sync_channel::<Option<Vec<u8>>>(1);
        let network = thread::spawn(move || -> io::Result<()> {
            loop {
                let frame = session.receive()?;
                let request: Request = serde_json::from_slice(&frame)
                    .map_err(|_| io::Error::other("invalid session request"))?;
                if send_request.send(request).is_err() {
                    return Ok(());
                }
                match read_reply.recv() {
                    Ok(Some(data)) => session.send(&data)?,
                    Ok(None) => return session.send(br#"[{"event":"closed"}]"#),
                    Err(_) => return Ok(()),
                }
            }
        });

        let mut changed = true;
        let mut last = Instant::now();
        let mut closing = None;
        let mut events = Vec::new();
        let sent_close = loop {
            let request = match requests.recv_timeout(Duration::from_millis(50)) {
                Ok(req) => Some(req),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
            };
            changed |= self.review.expire();
            changed |= self.expire_logs();
            let mut end = matches!(request, Some(Request::Close)) || Instant::now() >= self.expires;
            for _ in 0..8 {
                match input.try_recv() {
                    Ok(line) => {
                        changed = true;
                        if !self.owner(&line) {
                            end = true;
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        end = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            if end && closing.is_none() {
                self.grant = None;
                self.review.revoke();
                self.tasks.cancel_all();
                closing = Some(Instant::now());
            }
            if let Some(at) = closing {
                if request.is_some() {
                    break replies.send(None).is_ok();
                }
                if at.elapsed() >= Duration::from_millis(500) {
                    break false;
                }
                continue;
            }
            if last.elapsed() >= SILENCE {
                break false;
            }
            let Some(request) = request else {
                self.tasks.drain_cancelled(&mut events);
                observe(self);
                continue;
            };
            last = Instant::now();
            self.tasks.drain(&mut events);
            let status_requested = matches!(request, Request::Status | Request::Manage);
            if !matches!(request, Request::Status | Request::Poll) {
                let pending = self.grant.is_some();
                let reply = self.handle(request);
                changed |= pending != self.grant.is_some();
                eprintln!("Local: {reply}");
                events.push(reply);
            }
            observe(self);
            if changed || status_requested {
                events.push(self.status());
                changed = false;
            }
            if replies.send(Some(serde_json::to_vec(&events)?)).is_err() {
                break false;
            }
            events.clear();
        };
        self.tasks.cancel_all();
        drop(replies);
        if !sent_close {
            interrupt();
        }
        let result = network
            .join()
            .map_err(|_| io::Error::other("session thread failed"))?;
        if closing.is_some() && !sent_close {
            return Ok(());
        }
        if closing.is_none() && last.elapsed() >= SILENCE {
            return Err(io::ErrorKind::TimedOut.into());
        }
        result
    }
}

pub fn host(address: SocketAddr, lifetime: Duration, announce: bool) -> io::Result<()> {
    let admin = privilege::elevated()?;
    let socket = listen_with(address, announce.then_some(crate::discovery::Kind::Session))?;
    eprintln!(
        "Attended session for up to {} minutes. Allow repeated redacted diagnostic summaries including hardware, drivers, device issues, storage, battery, performance (including bounded CPU, memory, disk and optional GPU sensor sampling for up to 60 minutes), network counts, gateway and DNS configuration flags, crash metadata and event times (1-720 h). Also allows system/application event metadata for selected windows up to 30 days each. Message text requires separate consent per page. Keep this console open.",
        lifetime.as_secs() / 60
    );
    eprintln!(
        "Commands disabled. Local shell: {}. Privilege: {}",
        jobs::local_shell(),
        if admin {
            "ADMINISTRATOR / ROOT"
        } else {
            "standard"
        }
    );
    let interrupt = socket.try_clone()?;
    let session = pair(socket, false, approve)?;
    // Unblock the network loop and let Tasks::drop reap every worker before exit.
    ctrlc::set_handler(move || {
        let _ = interrupt.shutdown(Shutdown::Both);
    })
    .map_err(io::Error::other)?;
    eprintln!(
        "Session ready. Owner: pause | resume | review | readonly | cancel ID | status | close"
    );
    let mut host = Host::new(lifetime, admin);
    let result = host.serve(session, input(), |_| {});
    drop(host);
    eprintln!("Session ended. Pair again to reconnect.");
    result
}

fn parse(line: &str) -> Option<Request> {
    if let Some(text) = line.strip_prefix("exec ") {
        mendlan::approval::validate(text).ok()?;
        return Some(Request::Propose {
            line: text.to_string(),
        });
    }
    if line.split_whitespace().next() == Some("monitor") {
        return Some(Request::Monitor {
            plan: diagnostics::monitor::Plan::try_parse_from(line.split_whitespace()).ok()?,
        });
    }
    if line.split_whitespace().next() == Some("logs") {
        let mut parts = line.split('"');
        let before = parts.next()?;
        let mut args: Vec<_> = before.split_whitespace().collect();
        if let Some(source) = parts.next() {
            if args.last() != Some(&"--source") {
                return None;
            }
            args.push(source);
            args.extend(parts.next()?.split_whitespace());
            if parts.next().is_some() {
                return None;
            }
        }
        let query = diagnostics::logs::Query::try_parse_from(args).ok()?;
        return Some(Request::Logs { query });
    }
    match line.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["RUN", ticket] => Some(Request::Confirm {
            ticket: ticket.parse().ok()?,
            admin: false,
        }),
        ["RUN", "ADMIN", ticket] => Some(Request::Confirm {
            ticket: ticket.parse().ok()?,
            admin: true,
        }),
        ["inspect", name] | [name] if Topic::from_str(name, false).is_ok() => {
            Some(Request::Inspect {
                topic: Topic::from_str(name, false).ok()?,
            })
        }
        ["status" | "jobs" | "capabilities"] => Some(Request::Status),
        ["close"] => Some(Request::Close),
        ["diagnose"] => Some(Request::Diagnose { hours: 24 }),
        ["diagnose", h] => Some(Request::Diagnose {
            hours: h.parse().ok()?,
        }),
        ["cancel", id] => Some(Request::Cancel {
            id: id.parse().ok()?,
        }),
        _ => None,
    }
}

fn validate_status(status: &Value) -> io::Result<()> {
    if status
        .get("protocol")
        .is_some_and(|v| v.as_u64() != Some(PROTOCOL))
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "incompatible attended protocol; update both ends",
        ));
    }
    if !status["paused"].is_boolean()
        || !status["review"]["enabled"].is_boolean()
        || !status["tasks"].is_array()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid session status",
        ));
    }
    Ok(())
}

pub fn join(address: SocketAddr, save: Option<&std::path::Path>) -> io::Result<()> {
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
    let mut session = pair(socket, true, approve)?;
    let mut out = None;
    let mut initial = true;
    let mut available = Vec::<String>::new();
    let mut supports_monitor = false;
    let mut supports_logs = false;
    let mut supports_levels = false;
    let mut supports_cursor = false;
    let mut batch = checkup::Checkup::default();
    let input = input();
    eprintln!(
        "Session ready. Operator: checkup [crash|gpu|slow|battery|disk|network|app] | cancel checkup | diagnose [HOURS] | monitor [OPTIONS] | logs [OPTIONS] | inspect TOPIC | capabilities | jobs | cancel ID | exec LINE | close"
    );
    loop {
        let request = if initial {
            Request::Status
        } else {
            match input.recv_timeout(POLL) {
                Ok(line) => batch.input(&line).unwrap_or_else(|| {
                    eprintln!("Invalid action");
                    Request::Poll
                }),
                Err(mpsc::RecvTimeoutError::Timeout) => batch.next(),
                Err(mpsc::RecvTimeoutError::Disconnected) => Request::Close,
            }
        };
        let request = match request {
            Request::Monitor { .. } if !supports_monitor => {
                println!(
                    "{}",
                    json!({"event":"rejected","reason":"unsupported","topic":"monitor"})
                );
                Request::Poll
            }
            Request::Logs { ref query }
                if supports_logs && !supports_levels && query.broad_level() =>
            {
                eprintln!(
                    "Older host may return only warning or higher for info/all. Check host capabilities."
                );
                request
            }
            Request::Logs { ref query }
                if !supports_logs || (query.cursor.is_some() && !supports_cursor) =>
            {
                let rejected = json!({"event":"rejected","reason":"unsupported","topic":"logs"});
                println!("{rejected}");
                if let Some(progress) = batch.observe(&rejected) {
                    println!("{progress}");
                }
                Request::Poll
            }
            Request::Inspect { topic } if !available.iter().any(|name| name == topic.name()) => {
                let rejected = json!({"event":"rejected","reason":"unsupported","topic":topic});
                println!("{rejected}");
                if let Some(progress) = batch.observe(&rejected) {
                    println!("{progress}");
                }
                Request::Poll
            }
            other => other,
        };
        session.send(&serde_json::to_vec(&request)?)?;
        let events: Vec<Value> = serde_json::from_slice(&session.receive()?)
            .map_err(|_| io::Error::other("invalid session response"))?;
        if initial
            && !events
                .iter()
                .any(|e| e["event"] == "status" || e["event"] == "closed")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing initial session status",
            ));
        }
        for event in events {
            if event["event"] == "status" {
                validate_status(&event)?;
                if initial {
                    out = save.map(export::create).transpose()?;
                    initial = false;
                }
                supports_monitor = event["monitor"] == true;
                supports_logs = event["logs"] == true;
                supports_levels = event["log_levels"] == true;
                supports_cursor = event["log_cursor"] == true;
                available = serde_json::from_value(event["inspect"].clone()).unwrap_or_default();
            }
            if event["event"] == "status" && event["review"]["pending"]["waiting_for"] == "operator"
            {
                let word = if event["review"]["admin"] == true {
                    "RUN ADMIN"
                } else {
                    "RUN"
                };
                eprintln!(
                    "Check the exact command, privilege and shell in the status below. Confirm with {word} TICKET within 60 seconds. Output may be sensitive."
                );
            }
            writeln!(io::stdout(), "{event}")?;
            if let Some(file) = out.as_mut()
                && let Err(e) = export::append(file, &event, batch.focus(&event))
            {
                eprintln!("Stopped saving diagnostic results: {}", e.kind());
                out = None;
            }
            if let Some(progress) = batch.observe(&event) {
                println!("{progress}");
            }
            if event["event"] == "closed" {
                return Ok(());
            }
        }
        io::stdout().flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_revision_and_legacy_layout() {
        let mut status = Host::new(Duration::from_secs(60), false).status();
        assert_eq!(status["protocol"], 1);
        assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
        validate_status(&status).unwrap();
        for wrong in [json!(2), json!("1"), Value::Null] {
            status["protocol"] = wrong;
            assert_eq!(
                validate_status(&status).unwrap_err().kind(),
                io::ErrorKind::Unsupported
            );
        }
        for key in ["protocol", "version", "inspect", "logs"] {
            status.as_object_mut().unwrap().remove(key);
        }
        validate_status(&status).unwrap();
        status["paused"] = Value::Null;
        assert!(validate_status(&status).is_err());
    }
    #[test]
    fn only_owner_changes_permissions() {
        let mut host = Host::new(Duration::from_secs(10), false);
        assert!(host.owner("pause") && host.paused);
        assert!(parse("resume").is_none());
        assert!(parse("inspect disk extra").is_none());
        assert!(parse("inspect shell").is_none());
        assert_eq!(host.handle(parse("battery").unwrap())["reason"], "paused");
        assert!(
            serde_json::from_str::<Request>(r#"{"action":"inspect","topic":"disk","path":"/"}"#)
                .is_err()
        );
        assert_eq!(
            host.handle(Request::Diagnose { hours: 1 })["reason"],
            "paused"
        );
        assert!(serde_json::from_str::<Request>(r#"{"action":"resume"}"#).is_err());
        assert!(host.owner("resume") && !host.paused);
        assert_eq!(
            host.handle(Request::Diagnose { hours: 721 })["reason"],
            "invalid_request"
        );
        assert!(!host.owner("close"));
    }
    #[test]
    fn expired_or_abandoned_host_refuses_more_work() {
        for expired in [false, true] {
            let (host, mut client) = crate::pair(Purpose::Attended);
            let (tx, rx) = mpsc::channel();
            let lifetime = if expired {
                Duration::ZERO
            } else {
                drop(tx);
                Duration::from_secs(120)
            };
            let worker = thread::spawn(move || Host::new(lifetime, false).serve(host, rx, |_| {}));
            client.send(br#"{"action":"status"}"#).unwrap();
            assert_eq!(client.receive().unwrap(), br#"[{"event":"closed"}]"#);
            worker.join().unwrap().unwrap();
            assert!(client.receive().is_err());
        }
    }
    #[test]
    fn revoke_while_peer_is_silent_or_sending_a_partial_frame() {
        use std::net::TcpListener;
        for (action, partial) in [("pause", false), ("cancel 1", false), ("readonly", true)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let (owner_tx, owner_rx) = mpsc::channel();
            let (stopped, done) = mpsc::channel();
            let worker = thread::spawn(move || {
                let socket = listener.accept().unwrap().0;
                let session = pair(socket, false, |_| true).unwrap();
                let mut host = Host::new(Duration::from_secs(30), false);
                host.owner("review");
                host.tasks.start("command", host.expires, move |cancel| {
                    while !cancel() {
                        thread::sleep(Duration::from_millis(5))
                    }
                    stopped.send(()).unwrap();
                    Ok(json!("must not be delivered"))
                });
                host.serve(session, owner_rx, |_| {})
            });
            let mut stream = TcpStream::connect(addr).unwrap();
            let mut peer = pair(stream.try_clone().unwrap(), true, |_| true).unwrap();
            peer.send(br#"{"action":"status"}"#).unwrap();
            peer.receive().unwrap();
            if partial {
                stream.write_all(&[0]).unwrap();
            }
            owner_tx.send(action.to_string()).unwrap();
            done.recv_timeout(Duration::from_secs(1))
                .expect("revocation must not wait for another frame");
            if !partial {
                thread::sleep(Duration::from_millis(150));
                peer.send(br#"{"action":"status"}"#).unwrap();
                let reply: Value = serde_json::from_slice(&peer.receive().unwrap()).unwrap();
                assert_eq!(reply[0]["event"], "cancelled");
                assert!(reply[0]["result"].is_null());
                assert_eq!(reply[1]["paused"], action == "pause");
                assert_eq!(reply[1]["review"]["enabled"], action != "pause");
            }
            let closing = Instant::now();
            owner_tx.send("close".to_string()).unwrap();
            worker.join().unwrap().unwrap();
            assert!(
                closing.elapsed() < Duration::from_secs(2),
                "socket blocked local shutdown"
            );
        }
    }
}
