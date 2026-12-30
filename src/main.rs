mod diagnostics;
mod remote;

use clap::{Parser, Subcommand};
use mendlan::session::Session;
use std::{
    io,
    net::{SocketAddr, TcpListener, TcpStream},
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
        #[arg(long, default_value_t = 24,value_parser=clap::value_parser!(u16).range(1..=720))]
        hours: u16,
    },
    /// Authorize one Windows diagnostic report on a specific interface
    Serve { address: SocketAddr },
    /// Request one report, writing JSON to stdout
    Connect {
        address: SocketAddr,
        #[arg(long, default_value_t = 24,value_parser=clap::value_parser!(u16).range(1..=720))]
        hours: u16,
    },
}

fn approve(code: &str) -> bool {
    eprintln!(
        "Compare BOTH screens: {code}\nType YES only if all groups match. Any other input declines."
    );
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "YES"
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
            remote::serve(Session::pair(socket, false, approve)?, diagnostics::collect)?;
        }
        Action::Connect { address, hours } => {
            let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
            let report = remote::request(Session::pair(socket, true, approve)?, hours)?;
            println!("{}", report.json());
        }
    }
    Ok(())
}
