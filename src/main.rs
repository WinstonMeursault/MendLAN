mod diagnostics;
mod remote;

use clap::{Parser, Subcommand};
use mendlan::session::Session;
use std::{
    io::{self, Read},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "MendLAN | Attended, read-only LAN diagnostics")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Show the local build target
    Info,
    /// Collect a local Windows report
    Diagnose {
        #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u16).range(1..=720))]
        hours: u16,
    },
    /// Authorize one Windows diagnostic report on a specific interface
    Serve { address: SocketAddr },
    /// Request one report, writing JSON to stdout
    Connect {
        address: SocketAddr,
        #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u16).range(1..=720))]
        hours: u16,
    },
}

fn approve(code: &str) -> bool {
    eprintln!(
        "Compare BOTH screens: {code}\nWithin 60 seconds type YES only if all groups match. Any other input declines."
    );
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut answer = String::new();
        let _ = tx.send(io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "YES");
    });
    rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false)
}

fn attended(socket: TcpStream) -> io::Result<()> {
    let stop = socket.try_clone()?;
    let mut peer = socket.try_clone()?;
    let session = Session::pair(socket, false, approve)?;
    let (tx, rx) = mpsc::channel();
    eprintln!("Approved. Press Enter to cancel and close.");
    let cancel = tx.clone();
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = cancel.send(());
        let _ = stop.shutdown(Shutdown::Both);
    });
    remote::serve(session, |hours| {
        // After the one permitted request, further input or EOF ends the session.
        thread::spawn(move || {
            let _ = peer.read(&mut [0]);
            let _ = tx.send(());
            let _ = peer.shutdown(Shutdown::Both);
        });
        eprintln!("Collecting system, drivers and System events ({hours} h).");
        let result = diagnostics::collect_until(hours, || rx.try_recv().is_ok())?;
        eprintln!("Sending one report. No local copy saved.");
        Ok(result)
    })
}

fn main() -> io::Result<()> {
    match Cli::parse().command {
        Action::Diagnose { hours } => println!("{}", diagnostics::collect(hours)?.json()),
        Action::Info => println!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        Action::Serve { address } => {
            if !cfg!(windows) {
                return Err(io::Error::other("serve requires Windows"));
            }
            if address.ip().is_unspecified() {
                return Err(io::Error::other("specify one local IP address"));
            }
            let listener = TcpListener::bind(address)?;
            eprintln!(
                "Waiting on {} for one connection. Ctrl+C to exit.",
                listener.local_addr()?
            );
            let (socket, peer) = listener.accept()?;
            drop(listener);
            eprintln!(
                "Peer {peer} requests system and driver details and up to 30 days of System events. Messages may contain personal data. No cloud upload permission."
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
        Action::Connect { address, hours } => {
            let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
            let report = remote::request(Session::pair(socket, true, approve)?, hours)?;
            println!("{}", report.json());
        }
    }
    Ok(())
}
