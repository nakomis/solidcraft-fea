//! `hotspot`: turns FEA results into heat-map files SolidCraft inserts, and (later) runs the
//! analysis. The work is in the library crates; this is argument handling and files.

mod map_cmd;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "hotspot",
    version,
    about = "FEA results as heat maps for SolidCraft"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build heat maps from a run's results (a CalculiX run folder or its .frd file).
    Map(map_cmd::MapArgs),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Map(args) => map_cmd::run(&args),
    };
    match result {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            // `print_stderr` is denied in libraries; a CLI's own error line is its job.
            #[allow(clippy::print_stderr)]
            {
                eprintln!("hotspot: {e}");
            }
            ExitCode::FAILURE
        }
    }
}
