//! Foreground operator session. Only this process owns the paired connection.
use super::*;
use crate::diagnostics::{
    logs::{Channel, Level},
    report,
};
use std::{
    collections::BTreeMap,
    io::{BufReader, Read},
    sync::mpsc::SyncSender,
};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as local;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as local;

#[derive(Debug, clap::Subcommand, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    /// List task IDs, remaining time and pause state
    Status,
    /// Run the nine read-only checks
    Checkup,
    /// Request a read-only snapshot
    Inspect { topic: Topic },
    /// Request metadata only, never log messages
    Logs {
        #[arg(long,default_value_t=24,value_parser=clap::value_parser!(u16).range(1..=720))]
        hours: u16,
        #[arg(long, value_enum, ignore_case = true, default_value = "warning")]
        level: Level,
        #[arg(long, value_enum, default_value = "system")]
        channel: Channel,
        #[arg(long,default_value_t=10,value_parser=clap::value_parser!(u16).range(1..=20))]
        limit: u16,
    },
    /// Look up a task by ID
    Task {
        #[arg(value_parser=clap::value_parser!(u8).range(1..=32))]
        id: u8,
    },
    /// Cancel one running task
    Cancel {
        #[arg(value_parser=clap::value_parser!(u8).range(1..=32))]
        id: u8,
    },
    /// Cancel the current checkup
    CancelCheckup,
    /// End the pairing and discard results
    Close,
}

struct Call {
    op: Op,
    reply: SyncSender<Value>,
    done: Receiver<()>,
}
type Sender = SyncSender<Call>;

fn receive(stream: &mut impl Read, limit: u64) -> io::Result<Value> {
    let mut line = Vec::new();
    BufReader::new(stream.take(limit)).read_until(b'\n', &mut line)?;
    if !line.ends_with(b"\n") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(&line).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn serve(stream: &mut (impl Read + Write), tx: &Sender) -> io::Result<()> {
    let op = serde_json::from_value(receive(stream, 4096)?)?;
    let (reply, rx) = mpsc::sync_channel(1);
    let (done, ack) = mpsc::sync_channel(1);
    tx.send(Call {
        op,
        reply,
        done: ack,
    })
    .map_err(|_| io::ErrorKind::NotConnected)?;
    let answer = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| io::ErrorKind::TimedOut)?;
    writeln!(stream, "{answer}")?;
    stream.read_exact(&mut [0])?;
    let _ = done.send(());
    Ok(())
}

pub fn call(id: &str, op: Op) -> io::Result<Value> {
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut stream = local::connect(id)?;
    writeln!(stream, "{}", serde_json::to_string(&op)?)?;
    let answer = receive(&mut stream, 65536)?;
    stream.write_all(b"\n")?;
    Ok(answer)
}

#[derive(Default)]
struct Broker {
    batch: checkup::Checkup,
    tasks: BTreeMap<u64, Value>,
    paused: bool,
    remaining: u64,
    topics: Vec<String>,
    logs: bool,
    closed: bool,
}

fn rejected(reason: &str) -> Value {
    json!({"event":"rejected","reason":reason})
}

impl Broker {
    fn observe(&mut self, event: &Value) -> io::Result<Option<Value>> {
        let state = event["event"].as_str().ok_or(io::ErrorKind::InvalidData)?;
        if state == "closed" {
            self.closed = true;
            return Ok(Some(json!({"event":"closed"})));
        }
        if state == "status" {
            validate_status(event)?;
            self.paused = event["paused"] == true;
            self.remaining = event["remaining_seconds"]
                .as_u64()
                .ok_or(io::ErrorKind::InvalidData)?;
            self.topics = serde_json::from_value(event["inspect"].clone()).unwrap_or_default();
            self.logs = event["logs"] == true;
            if self.paused {
                self.tasks.clear();
                self.batch = checkup::Checkup::default();
            }
        }
        self.batch.observe(event);
        if self.paused {
            return Ok(None);
        }
        let id = event["id"].as_u64().unwrap_or_default();
        let kind = event["kind"].as_str().unwrap_or_default();
        match state {
            "started"
                if (1..=32).contains(&id)
                    && (matches!(kind, "logs" | "diagnose")
                        || Topic::from_str(kind, false).is_ok()) =>
            {
                let started = json!({"event":"started","id":id,"kind":kind});
                self.tasks.insert(id, started.clone());
                Ok(Some(started))
            }
            "completed" | "cancelled" | "failed" => {
                if let Some(row) = self.tasks.get_mut(&id)
                    && row["kind"] == kind
                    && row["event"] == "started"
                {
                    row["event"] = json!(state);
                    if state == "completed" {
                        row["result"] = report::safe_result(&event["result"])?;
                    } else if state == "failed" {
                        row["reason"] = json!(report::safe_reason(
                            event["reason"].as_str().unwrap_or_default()
                        ));
                    }
                }
                Ok(None)
            }
            "cancelling" => Ok(Some(json!({"event":"cancelling","id":id}))),
            "rejected" => Ok(Some(rejected(match event["reason"].as_str() {
                Some(
                    v @ ("busy" | "paused" | "session_limit" | "not_running" | "unsupported"
                    | "invalid_log_query"),
                ) => v,
                _ => "rejected",
            }))),
            _ => Ok(None),
        }
    }

    fn exchange(&mut self, session: &mut Session, request: Request) -> io::Result<Value> {
        let supported = match &request {
            Request::Inspect { topic } => self.topics.iter().any(|name| name == topic.name()),
            Request::Logs { query } => self.logs && !query.messages,
            Request::Status
            | Request::Poll
            | Request::Close
            | Request::Cancel { .. }
            | Request::Diagnose { .. } => true,
            _ => false,
        };
        if !supported {
            let error = rejected("unsupported");
            self.batch.observe(&error);
            return Ok(error);
        }
        let status = matches!(request, Request::Status);
        session.send(&serde_json::to_vec(&request)?)?;
        let events: Vec<Value> = serde_json::from_slice(&session.receive()?)?;
        if status
            && !events
                .iter()
                .any(|e| e["event"] == "status" || e["event"] == "closed")
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut result = Value::Null;
        for e in events {
            if let Some(reply) = self.observe(&e)? {
                result = reply;
            }
        }
        Ok(result)
    }

    fn handle(&mut self, session: &mut Session, op: Op) -> io::Result<Value> {
        self.exchange(session, Request::Status)?;
        if self.closed {
            return Ok(json!({"event":"closed"}));
        }
        let request = match op {
            Op::Cancel { id } | Op::Task { id } if !(1..=32).contains(&id) => {
                return Ok(rejected("invalid_id"));
            }
            Op::Logs { hours, limit, .. }
                if !(1..=720).contains(&hours) || !(1..=20).contains(&limit) =>
            {
                return Ok(rejected("invalid_log_query"));
            }
            Op::Status => {
                let tasks: Vec<_> = self
                    .tasks
                    .values()
                    .map(|r| json!({"id":r["id"],"kind":r["kind"],"state":r["event"]}))
                    .collect();
                return Ok(
                    json!({"event":"status","paused":self.paused,"remaining_seconds":self.remaining,"checkup":self.batch.active(),"tasks":tasks}),
                );
            }
            Op::Close => Request::Close,
            _ if self.paused => return Ok(rejected("paused")),
            Op::Task { id } => {
                return Ok(self
                    .tasks
                    .get(&u64::from(id))
                    .cloned()
                    .unwrap_or_else(|| rejected("not_found")));
            }
            Op::Cancel { id } => Request::Cancel { id: id.into() },
            Op::Checkup | Op::CancelCheckup => {
                let start = matches!(op, Op::Checkup);
                if self.batch.active() == start {
                    return Ok(rejected(if start { "busy" } else { "not_running" }));
                }
                self.batch
                    .input(if start { "checkup" } else { "cancel checkup" });
                return Ok(json!({"event":if start{"checkup_started"}else{"checkup_cancelling"}}));
            }
            Op::Inspect { topic } => Request::Inspect { topic },
            Op::Logs {
                hours,
                level,
                channel,
                limit,
            } => {
                let level = level.to_possible_value().unwrap();
                let channel = channel.to_possible_value().unwrap();
                parse(&format!(
                    "logs --hours {hours} --level {} --channel {} --limit {limit}",
                    level.get_name(),
                    channel.get_name()
                ))
                .ok_or(io::ErrorKind::InvalidInput)?
            }
        };
        self.exchange(session, request)
    }
}

pub fn open(address: SocketAddr) -> io::Result<()> {
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
    let mut session = pair(socket, true, approve)?;
    let mut broker = Broker::default();
    broker.exchange(&mut session, Request::Status)?;
    if broker.closed {
        return Ok(());
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let id = format!("{:032x}", u128::from_be_bytes(bytes));
    let (tx, rx) = mpsc::sync_channel(1);
    let (stop, interrupted) = mpsc::sync_channel(1);
    ctrlc::set_handler(move || {
        let _ = stop.try_send(());
    })
    .map_err(io::Error::other)?;
    let _guard = local::listen(&id, tx)?;
    let input = input();
    println!("{}", json!({"session":id}));
    eprintln!("Keep this terminal open. Type close to end the session.");
    while !broker.closed {
        if interrupted.try_recv().is_ok() {
            broker.exchange(&mut session, Request::Close)?;
            break;
        }
        match input.try_recv() {
            Ok(line) if line.trim() != "close" => (),
            Ok(_) | Err(mpsc::TryRecvError::Disconnected) => {
                broker.exchange(&mut session, Request::Close)?;
                break;
            }
            _ => (),
        }
        if let Ok(call) = rx.recv_timeout(POLL) {
            let reply = broker.handle(&mut session, call.op)?;
            let _ = call.reply.send(reply);
            if broker.closed {
                let _ = call.done.recv_timeout(Duration::from_secs(1));
                break;
            }
        }
        if !broker.closed {
            let request = broker.batch.next();
            broker.exchange(&mut session, request)?;
        }
    }
    Ok(())
}
