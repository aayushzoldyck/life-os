mod cli;
mod commands;
mod config;
mod database;
mod diagnostics;
mod models;
mod repositories;
mod services;

use anyhow::Result;
use clap::{CommandFactory, Parser};

use cli::{Cli, Commands};
use database::Database;

fn main() -> Result<()> {
    exit_quietly_when_output_is_closed();

    // `--help`, `--version` and parse errors exit inside `parse()`,
    // before the database is ever touched.
    let cli = Cli::parse();
    if cli.verbose {
        diagnostics::enable();
    }

    // No subcommand is not an error: show help and exit successfully.
    let Some(command) = cli.command else {
        Cli::command().print_help()?;
        return Ok(());
    };

    let paths = config::resolve(cli.db)?;
    diagnostics::log(|| {
        format!(
            "LifeOS {} on {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS
        )
    });
    diagnostics::log(|| match &paths.config_file {
        Some(file) if paths.config_file_found => format!("Config file: {}", file.display()),
        Some(file) => format!("No config file at {}", file.display()),
        None => "No config file location (data folder unknown)".to_string(),
    });
    diagnostics::log(|| {
        format!(
            "Database: {} (from {})",
            paths.database.display(),
            paths.database_source
        )
    });

    let open = || -> Result<Database> {
        let database = Database::open(&paths.database)?;
        diagnostics::log(|| "Database opened and up to date".to_string());
        Ok(database)
    };
    let backup_dir = paths.backup_dir.as_deref();

    match command {
        // Works even when the database can't be opened.
        Commands::Config => commands::config::run(&paths),
        Commands::Today => commands::today::run(&open()?),
        Commands::Task(command) => commands::task::run(command, &open()?),
        Commands::Note(command) => commands::note::run(command, &open()?),
        Commands::Habit(command) => commands::habit::run(command, &open()?),
        Commands::Stats { report } => commands::stats::run(report, &open()?),
        Commands::Backup { path } => commands::backup::run(path, &open()?, backup_dir),
        Commands::Restore { path } => commands::restore::run(path, &mut open()?, backup_dir),
    }
}

/// `life task list | head -1` closes the pipe early, and `println!` then
/// panics (exit code 101 and a Rust panic message). Commands that use
/// `println!` only print after their change is saved (or change nothing),
/// so the reader simply stopped reading: exit 0 quietly instead. `restore`,
/// which must print before it acts, doesn't use `println!`: it writes with
/// checked `writeln!` and fails with exit code 1 instead of reaching here.
/// Other output errors (e.g. a full disk when redirecting to a file) still
/// fail loudly.
///
/// ponytail: matches std's "failed printing to stdout" panic text and the
/// broken-pipe OS error codes; switch the commands to `writeln!` and
/// handle `ErrorKind::BrokenPipe` if that text ever changes.
fn exit_quietly_when_output_is_closed() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .unwrap_or_default();
        // EPIPE on Linux/macOS; ERROR_NO_DATA and ERROR_BROKEN_PIPE on Windows.
        let broken_pipe = ["(os error 32)", "(os error 232)", "(os error 109)"]
            .iter()
            .any(|code| message.ends_with(code));
        if message.starts_with("failed printing to stdout") && broken_pipe {
            std::process::exit(0);
        }
        default_hook(info);
    }));
}
