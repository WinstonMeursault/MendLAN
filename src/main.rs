mod attended;
mod diagnostics;
mod discovery;
mod files;
mod jobs;
mod privilege;
mod remote;

use clap::{Parser, Subcommand};
use diagnostics::report::{self, Format};
#[cfg(test)]
use mendlan::session::Purpose;
use mendlan::session::Session;
use std::{
    io,
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "MendLAN | Attended LAN diagnostics and maintenance")]
struct Cli {
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Open the local owner's browser console (default without arguments)
    Gui {
        /// Print the private URL without launching a browser
        #[arg(long)]
        no_open: bool,
    },
    /// Host one attended, time-limited session. Starts read-only.
    Host {
        address: SocketAddr,
        #[arg(long,default_value_t=30,value_parser=clap::value_parser!(u64).range(1..=120))]
        minutes: u64,
        /// Announce this attended listener for discover --sessions
        #[arg(long)]
        announce: bool,
    },
    /// Join an attended session. Read actions from stdin and emit JSON Lines.
    Join {
        address: SocketAddr,
        /// Save successful diagnostic results to a new local JSONL file. Excludes commands and log text.
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// Maintain a foreground read-only operator session for local tools
    Session {
        address: SocketAddr,
        /// Write filtered task results to a new operator-owned JSONL file
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// Serve read-only diagnostic MCP tools on stdio for one session
    Mcp { session: String },
    /// Use an existing session from the same OS account
    Ctl {
        session: String,
        #[command(subcommand)]
        operation: attended::manager::Op,
    },
    /// Review one proposed command locally
    Maintain {
        address: SocketAddr,
        #[arg(long, default_value_t=3600, value_parser=clap::value_parser!(u64).range(1..=86400))]
        timeout: u64,
        /// Refuse to listen without a locally elevated token
        #[arg(long)]
        require_admin: bool,
    },
    /// Propose one command for approval on both screens
    Exec { address: SocketAddr, line: String },
    /// Wait for an upload into this local path
    Accept { address: SocketAddr, path: PathBuf },
    /// Offer this local file for one download
    Offer { address: SocketAddr, path: PathBuf },
    /// Send this local file to an accepting peer
    Upload { address: SocketAddr, path: PathBuf },
    /// Save an offered file at this local path
    Download { address: SocketAddr, path: PathBuf },
    /// Listen for nearby diagnostic or attended announcements; print candidate addresses as JSON
    Discover {
        #[arg(long, default_value = "0.0.0.0")]
        interface: Ipv4Addr,
        /// Show attended hosts for join instead of one-shot diagnostic listeners
        #[arg(long)]
        sessions: bool,
        #[arg(long,default_value_t=3,value_parser=clap::value_parser!(u64).range(1..=15))]
        seconds: u64,
    },
    /// Sample local performance for a finite period, emitting JSON at completion
    Monitor(diagnostics::monitor::Plan),
    /// Query event metadata in a bounded time window
    Logs(diagnostics::logs::Query),
    /// Read one local diagnostic snapshot without collecting a full report
    Inspect { topic: diagnostics::inspect::Topic },
    /// Show the local build target
    Info,
    /// Preview a redacted offline checkup as JSON Lines, without a peer
    Checkup {
        /// Also write the same preview to a new file
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Convert an offline bundle, raw JSON or join --save JSONL (use - for stdin)
    Report {
        input: PathBuf,
        #[arg(long, value_enum, default_value = "markdown")]
        format: Format,
    },
    /// Align event indexes, crashes and existing samples around an RFC3339 timestamp
    Incident {
        /// Incident timestamp with Z or an explicit UTC offset
        #[arg(long)]
        at: String,
        /// Minutes before and after the incident
        #[arg(long,default_value_t=15,value_parser=clap::value_parser!(u16).range(1..=1440))]
        minutes: u16,
        /// Analyze a saved JSONL or bundle without probing this computer
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "summary")]
        format: Format,
    },
    /// Compare two redacted checkup bundles or join --save JSONL files
    Diff {
        before: PathBuf,
        after: PathBuf,
        #[arg(long, value_enum, default_value = "markdown")]
        format: Format,
    },
    /// Collect a local diagnostic report
    Diagnose {
        #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u16).range(1..=720))]
        hours: u16,
        /// Emit a redacted report instead of raw diagnostic JSON
        #[arg(long, value_enum)]
        format: Option<Format>,
    },
    /// Authorize one diagnostic report on a specific interface
    Serve {
        address: SocketAddr,
        /// Announce this waiting diagnostic port on the selected IPv4 LAN
        #[arg(long)]
        announce: bool,
    },
    /// Request one report, writing JSON to stdout
    Connect {
        address: SocketAddr,
        #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u16).range(1..=720))]
        hours: u16,
        /// Emit a redacted report instead of raw diagnostic JSON
        #[arg(long, value_enum)]
        format: Option<Format>,
    },
}

fn approve(code: &str) -> bool {
    eprintln!(
        "Compare BOTH screens: {code}\nWithin 60 seconds type YES only if all groups match. Any other input declines."
    );
    confirm("YES")
}

fn confirm(required: &str) -> bool {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_ok() {
            let _ = tx.send(answer);
        }
    });
    rx.recv_timeout(Duration::from_secs(60))
        .is_ok_and(|answer| answer.trim() == required)
}

fn attended(socket: TcpStream) -> io::Result<()> {
    let stop = socket.try_clone()?;
    let peer = socket.try_clone()?;
    let session = Session::pair(socket, false, approve)?;
    let (tx, rx) = mpsc::channel();
    eprintln!("Approved. Press Enter to cancel and close.");

    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = tx.send(());
        let _ = stop.shutdown(Shutdown::Both);
    });
    remote::serve(session, |hours| {
        eprintln!("Collecting system, drivers and system events ({hours} h).");
        // Only peek while collecting: the protocol reader owns the delivery receipt.
        peer.set_nonblocking(true)?;
        let result = diagnostics::collect_until(hours, || {
            rx.try_recv().is_ok()
                || !matches!(peer.peek(&mut [0]),Err(e) if e.kind()==io::ErrorKind::WouldBlock)
        })?;
        peer.set_nonblocking(false)?;
        eprintln!("Sending one report. No local copy saved.");
        Ok(result)
    })
}

fn listen(address: SocketAddr) -> io::Result<TcpStream> {
    listen_with(address, None)
}

fn listen_with(address: SocketAddr, announce: Option<discovery::Kind>) -> io::Result<TcpStream> {
    if address.ip().is_unspecified() {
        return Err(io::Error::other("specify one local IP address"));
    }
    let listener = TcpListener::bind(address)?;
    eprintln!(
        "Waiting on {} for one connection. Ctrl+C to exit.",
        listener.local_addr()?
    );
    let (socket, peer) = if let Some(kind) = announce {
        discovery::accept(&listener, Some(kind), || false)?
    } else {
        listener.accept()?
    };
    drop(listener);
    eprintln!("Connected: {peer}");
    Ok(socket)
}

fn main() -> io::Result<()> {
    match Cli::parse()
        .command
        .unwrap_or(Action::Gui { no_open: false })
    {
        Action::Gui { no_open } => attended::gui::run(no_open)?,
        Action::Host {
            address,
            minutes,
            announce,
        } => attended::host(address, Duration::from_secs(minutes * 60), announce)?,
        Action::Mcp { session } => attended::mcp::run(&session)?,
        Action::Session { address, save } => attended::manager::open(address, save.as_deref())?,
        Action::Ctl { session, operation } => {
            println!("{}", attended::manager::call(&session, operation, false)?)
        }
        Action::Join { address, save } => attended::join(address, save.as_deref())?,
        Action::Maintain {
            address,
            timeout,
            require_admin,
        } => {
            let admin = privilege::elevated()?;
            privilege::check(require_admin, admin)?;
            eprintln!(
                "Local privilege: {}",
                if admin {
                    "ADMINISTRATOR / ROOT"
                } else {
                    "standard user"
                }
            );
            jobs::host(address, timeout, admin)?;
        }
        Action::Exec { address, line } => std::process::exit(jobs::request(address, &line)?),
        Action::Accept { address, path } => files::run(address, &path, false, false)?,
        Action::Offer { address, path } => files::run(address, &path, false, true)?,
        Action::Upload { address, path } => files::run(address, &path, true, true)?,
        Action::Download { address, path } => files::run(address, &path, true, false)?,
        Action::Checkup { export } => report::offline::run(export.as_deref())?,
        Action::Report { input, format } => report::convert(&input, format)?,
        Action::Incident {
            at,
            minutes,
            input,
            format,
        } => report::incident::run(&at, minutes, input.as_deref(), format)?,
        Action::Diff {
            before,
            after,
            format,
        } => report::diff(&before, &after, format)?,
        Action::Diagnose { hours, format } => diagnostics::collect(hours)?.emit(format)?,
        Action::Monitor(plan) => {
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            ctrlc::set_handler(move || flag.store(true, Ordering::Release))
                .map_err(io::Error::other)?;
            println!("{}", plan.run(&|| stop.load(Ordering::Acquire))?);
        }
        Action::Logs(query) => println!("{}", query.resolve()?.run(&|| false)?),
        Action::Inspect { topic } => match diagnostics::inspect::inspect(topic, &|| false) {
            Ok(data) => println!("{data}"),
            Err(e) => {
                println!(
                    "{}",
                    serde_json::json!({"topic":topic,"error":diagnostics::inspect::reason(&e)})
                );
                std::process::exit(1)
            }
        },
        Action::Info => println!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        Action::Discover {
            interface,
            seconds,
            sessions,
        } => {
            let addresses = discovery::discover(
                if sessions {
                    discovery::Kind::Session
                } else {
                    discovery::Kind::Diagnostic
                },
                interface,
                seconds,
            )
            .inspect_err(|_| eprintln!("{}", discovery::HINT))?;
            if addresses.is_empty() {
                eprintln!("No announcements received. {}", discovery::HINT);
            } else {
                eprintln!("Unverified candidates. Check the address and compare both screens.");
            }
            println!("{}", serde_json::to_string(&addresses)?);
        }
        Action::Serve { address, announce } => {
            let socket = listen_with(address, announce.then_some(discovery::Kind::Diagnostic))?;
            let peer = socket.peer_addr()?;
            eprintln!(
                "Peer {peer} requests system and driver details and up to 30 days of system events. Messages may contain personal data. No cloud upload permission."
            );
            let result = attended(socket);
            eprintln!(
                "Session closed: {}",
                if result.is_ok() {
                    "report sent"
                } else {
                    "declined, cancelled or failed"
                }
            );
            result?;
        }
        Action::Connect {
            address,
            hours,
            format,
        } => {
            let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))
                .inspect_err(|_| eprintln!("{}", discovery::HINT))?;
            let report = remote::request(Session::pair(socket, true, approve)?, hours)?;
            report.emit(format)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn pair(purpose: Purpose) -> (Session, Session) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let host = std::thread::spawn(move || {
        Session::pair_for(listener.accept().unwrap().0, false, purpose, |_| true).unwrap()
    });
    let client =
        Session::pair_for(TcpStream::connect(addr).unwrap(), true, purpose, |_| true).unwrap();
    (host.join().unwrap(), client)
}
#[cfg(test)]
mod approval_tests {
    use mendlan::approval::{ApprovedCommand, propose};
    #[test]
    fn both_parties_must_confirm_the_same_line() {
        for (owner, operator) in [(false, true), (true, false), (true, true)] {
            let (mut host, mut client) = crate::pair(mendlan::session::Purpose::Command);
            let text = "Write-Output '测试'";
            let task = std::thread::spawn(move || {
                ApprovedCommand::review(&mut host, |shown| owner && shown == text)
            });
            assert_eq!(
                propose(&mut client, text, |shown| operator && shown == text).is_ok(),
                owner && operator
            );
            drop(client);
            let result = task.join().unwrap();
            assert_eq!(result.is_ok(), owner && operator);
            if let Ok(approved) = result {
                assert_eq!(approved.into_line(), text);
            }
        }
    }
}
