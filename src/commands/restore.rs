use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Local;

use super::confirm;
use crate::database::{Contents, Database};
use crate::diagnostics;

/// Runs `life restore PATH`: check the backup, show both databases, ask,
/// save a safety copy of the current data, then replace it.
///
/// Every line is written with `writeln!` and checked, instead of
/// `println!`: if the output can't be written (e.g. the reading program
/// has closed it), the restore stops with an error before replacing
/// anything, and it never reports success for a restore that didn't happen.
pub fn run(path: PathBuf, database: &mut Database, backup_dir: Option<&Path>) -> Result<()> {
    let candidate = database
        .prepare_restore(&path)
        .context("Restore cancelled; your database was not changed")?;
    diagnostics::log(|| {
        format!(
            "Backup {} passed checks (schema version {})",
            candidate.source.display(),
            candidate.source_version
        )
    });
    let current = database
        .contents()
        .context("Restore cancelled; your database was not changed")?;
    let live_path = database
        .file_path()
        .map_or_else(|| "(in memory)".to_string(), |p| p.display().to_string());

    let mut out = io::stdout();
    show_comparison(
        &mut out,
        &candidate.source,
        &live_path,
        current,
        candidate.contents,
    )
    .context("Restore cancelled: could not write the output; your database was not changed")?;

    if !confirm("Replace ALL current data with this backup?")? {
        writeln!(out, "Cancelled. Your database was not changed.")
            .context("Could not write the output; your database was not changed")?;
        return Ok(());
    }

    let safety_path = database.default_backup_path(
        backup_dir,
        "lifeos-pre-restore",
        Local::now().naive_local(),
    )?;
    let safety = database.backup_to(&safety_path).context(
        "Restore cancelled: could not save a copy of the current database first; \
         your database was not changed",
    )?;
    writeln!(out, "Saved the current data to: {}", safety.display()).with_context(|| {
        format!(
            "Restore cancelled: could not write the output, so the restore was not \
             started; your database was not changed (a safety copy was already saved \
             to {})",
            safety.display()
        )
    })?;

    database.apply_restore(candidate).with_context(|| {
        format!(
            "Restore failed. Your previous data is safe in {}. \
             To go back to it, run: life restore \"{}\"",
            safety.display(),
            safety.display()
        )
    })?;

    writeln!(
        out,
        "Restore complete. The database was checked and matches the backup."
    )
    .and_then(|()| {
        writeln!(
            out,
            "To undo this restore, run: life restore \"{}\"",
            safety.display()
        )
    })
    .with_context(|| {
        format!(
            "The restore completed, but its result could not be written to the \
             output. To undo it, run: life restore \"{}\"",
            safety.display()
        )
    })?;
    Ok(())
}

/// The paths and a current-versus-backup table of record counts.
fn show_comparison(
    out: &mut impl Write,
    source: &Path,
    live_path: &str,
    current: Contents,
    backup: Contents,
) -> io::Result<()> {
    writeln!(out, "Restore from: {}", source.display())?;
    writeln!(out, "Replaces:     {live_path}")?;
    writeln!(out)?;
    writeln!(out, "  {:<11}{:>8}{:>9}", "", "current", "backup")?;
    for (label, now, then) in [
        ("Tasks", current.tasks, backup.tasks),
        ("Notes", current.notes, backup.notes),
        ("Habits", current.habits, backup.habits),
        ("Check-ins", current.check_ins, backup.check_ins),
    ] {
        writeln!(out, "  {label:<11}{now:>8}{then:>9}")?;
    }
    writeln!(out)
}
