mod cli;
mod commands;
mod database;
mod models;
mod repositories;
mod services;

use anyhow::Result;
use clap::{CommandFactory, Parser};

use cli::{Cli, Commands};
use database::Database;

fn main() -> Result<()> {
    // `--help`, `--version` and parse errors exit inside `parse()`,
    // before the database is ever touched.
    let cli = Cli::parse();

    // No subcommand is not an error: show help and exit successfully.
    let Some(command) = cli.command else {
        Cli::command().print_help()?;
        return Ok(());
    };

    let database = Database::open_default()?;

    match command {
        Commands::Today => commands::today::run(&database),
        Commands::Task(command) => commands::task::run(command, &database),
        Commands::Note(command) => commands::note::run(command, &database),
        Commands::Habit(command) => commands::habit::run(command, &database),
        Commands::Stats { report } => commands::stats::run(report, &database),
        Commands::Backup { path } => commands::backup::run(path, &database),
    }
}
