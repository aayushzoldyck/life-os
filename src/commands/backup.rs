use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Local;

use crate::database::Database;
use crate::diagnostics;

/// Runs `life backup [PATH]` and prints where the backup was written.
pub fn run(path: Option<PathBuf>, database: &Database, backup_dir: Option<&Path>) -> Result<()> {
    let destination = match path {
        Some(path) => path,
        None => {
            database.default_backup_path(backup_dir, "lifeos-backup", Local::now().naive_local())?
        }
    };
    diagnostics::log(|| format!("Writing backup to {}", destination.display()));

    let written = database
        .backup_to(&destination)
        .context("Backup failed; the database was not changed")?;

    println!("Backup created: {}", written.display());
    println!("Keep a copy somewhere safe, ideally off this computer.");
    Ok(())
}
