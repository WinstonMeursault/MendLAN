mod diagnostics;
use clap::{Parser, Subcommand};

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
    /// Collect a local Windows report (1 to 720 hours)
    Diagnose {
        #[arg(long, default_value_t = 24)]
        hours: u16,
    },
}

fn main() -> std::io::Result<()> {
    match Cli::parse().command {
        Action::Diagnose { hours } => println!("{}", diagnostics::collect(hours)?.json()),
        Action::Info => println!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    }
    Ok(())
}
