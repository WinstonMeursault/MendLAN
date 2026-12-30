mod diagnostics;
mod files;
use std::path::PathBuf;
mod remote;

use clap::{Parser, Subcommand};
use mendlan::session::Session;
use std::{
    io,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "MendLAN | Attended LAN diagnostics and maintenance")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Wait for an upload into this local path
    Accept { address: SocketAddr, path: PathBuf },
    /// Offer this local file for one download
    Offer { address: SocketAddr, path: PathBuf },
    /// Send this local file to an accepting peer
    Upload { address: SocketAddr, path: PathBuf },
    /// Save an offered file at this local path
    Download { address: SocketAddr, path: PathBuf },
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
        eprintln!("Collecting system, drivers and System events ({hours} h).");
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
    eprintln!("Connected: {peer}");
    Ok(socket)
}

fn main() -> io::Result<()> {
    match Cli::parse().command {
        Action::Accept { address, path } => files::run(address, &path, false, false)?,
        Action::Offer { address, path } => files::run(address, &path, false, true)?,
        Action::Upload { address, path } => files::run(address, &path, true, true)?,
        Action::Download { address, path } => files::run(address, &path, true, false)?,
        Action::Diagnose { hours } => println!("{}", diagnostics::collect(hours)?.json()),
        Action::Info => println!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        Action::Serve { address } => {
            if !cfg!(windows) {
                return Err(io::Error::other("serve requires Windows"));
            }
            let socket = listen(address)?;
            let peer = socket.peer_addr()?;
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
