//! One foreground pairing. Each request doubles as a heartbeat, even while idle.
mod tasks;
use crate::{approve, diagnostics, listen};
use mendlan::session::{Purpose, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    net::{SocketAddr, TcpStream},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use tasks::Tasks;

const POLL: Duration = Duration::from_millis(200);
const SILENCE: Duration = Duration::from_secs(8);

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
enum Request {
    Poll,
    Status,
    Close,
    Diagnose { hours: u16 },
    Cancel { id: usize },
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

fn pair(socket: TcpStream, client: bool) -> io::Result<Session> {
    let control = socket.try_clone()?;
    let session = Session::pair_for(socket, client, Purpose::Attended, approve)?;
    control.set_read_timeout(Some(SILENCE))?;
    control.set_write_timeout(Some(SILENCE))?;
    Ok(session)
}

struct Host {
    expires: Instant,
    paused: bool,
    tasks: Tasks,
}

impl Host {
    fn new(lifetime: Duration) -> Self {
        Self {
            expires: Instant::now() + lifetime,
            paused: false,
            tasks: Tasks::default(),
        }
    }

    fn owner(&mut self, line: &str) -> bool {
        match line.trim() {
            "pause" => {
                self.paused = true;
                self.tasks.cancel_all();
            }
            "resume" => self.paused = false,
            "status" => (),
            "close" => return false,
            _ => match parse(line) {
                Some(Request::Cancel { id }) if self.tasks.cancel(id) => (),
                _ => eprintln!("Owner: pause | resume | cancel ID | status | close"),
            },
        }
        eprintln!("Local: {}", self.status());
        true
    }

    fn status(&self) -> Value {
        json!({"event":"status","paused":self.paused,"tasks":self.tasks.status(),"remaining_seconds":self.expires.saturating_duration_since(Instant::now()).as_secs()})
    }

    fn handle(&mut self, req: Request) -> Value {
        match req {
            Request::Cancel { id } if self.tasks.cancel(id) => {
                json!({"event":"cancelling","id":id})
            }
            Request::Cancel { id } => json!({"event":"rejected","reason":"not_running","id":id}),
            _ if self.paused => json!({"event":"rejected","reason":"paused"}),
            Request::Diagnose { hours } if (1..=720).contains(&hours) => {
                eprintln!("Read-only diagnosis requested ({hours} h)");
                self.tasks.start("diagnose", self.expires, move |cancel| {
                    diagnostics::collect_until(hours, cancel)?.redacted()
                })
            }
            _ => json!({"event":"rejected","reason":"invalid_request"}),
        }
    }

    fn serve(&mut self, mut session: Session, input: Receiver<String>) -> io::Result<()> {
        let mut changed = true;
        loop {
            let frame = session.receive()?;
            let request: Request = serde_json::from_slice(&frame)
                .map_err(|_| io::Error::other("invalid session request"))?;
            let mut closing = matches!(request, Request::Close) || Instant::now() >= self.expires;
            for _ in 0..8 {
                match input.try_recv() {
                    Ok(line) => {
                        changed = true;
                        if !self.owner(&line) {
                            closing = true;
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        closing = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            if closing {
                drop(std::mem::take(&mut self.tasks));
                session.send(br#"[{"event":"closed"}]"#)?;
                return Ok(());
            }
            let mut events = Vec::new();
            self.tasks.drain(&mut events);
            if !matches!(request, Request::Status | Request::Poll) {
                let reply = self.handle(request);
                eprintln!("Local: {reply}");
                events.push(reply);
            } else if changed || matches!(request, Request::Status) {
                events.push(self.status());
                changed = false;
            }
            session.send(&serde_json::to_vec(&events)?)?;
        }
    }
}

pub fn host(address: SocketAddr, lifetime: Duration) -> io::Result<()> {
    let socket = listen(address)?;
    eprintln!(
        "Attended session for up to {} minutes. Allow repeated redacted diagnostic summaries (1-720 h). Keep this console open.",
        lifetime.as_secs() / 60
    );
    let session = pair(socket, false)?;
    eprintln!("Session ready. Owner: pause | resume | cancel ID | status | close");
    let result = Host::new(lifetime).serve(session, input());
    eprintln!("Session ended. Pair again to reconnect.");
    result
}

fn parse(line: &str) -> Option<Request> {
    match line.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["status" | "jobs"] => Some(Request::Status),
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

pub fn join(address: SocketAddr) -> io::Result<()> {
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
    let mut session = pair(socket, true)?;
    let input = input();
    eprintln!("Session ready. Operator: diagnose [HOURS] | jobs | cancel ID | close");
    loop {
        let request = match input.recv_timeout(POLL) {
            Ok(line) => parse(&line).unwrap_or_else(|| {
                eprintln!("Invalid action");
                Request::Poll
            }),
            Err(mpsc::RecvTimeoutError::Timeout) => Request::Poll,
            Err(mpsc::RecvTimeoutError::Disconnected) => Request::Close,
        };
        session.send(&serde_json::to_vec(&request)?)?;
        let events: Vec<Value> = serde_json::from_slice(&session.receive()?)
            .map_err(|_| io::Error::other("invalid session response"))?;
        for event in events {
            writeln!(io::stdout(), "{event}")?;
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
    fn only_owner_changes_permissions() {
        let mut host = Host::new(Duration::from_secs(10));
        assert!(host.owner("pause") && host.paused);
        assert!(parse("resume").is_none());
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
            let worker = thread::spawn(move || Host::new(lifetime).serve(host, rx));
            client.send(br#"{"action":"status"}"#).unwrap();
            assert_eq!(client.receive().unwrap(), br#"[{"event":"closed"}]"#);
            worker.join().unwrap().unwrap();
            assert!(client.receive().is_err());
        }
    }
}
