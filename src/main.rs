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
}

fn main() {
    match Cli::parse().command {
        Action::Info => println!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    }
}
