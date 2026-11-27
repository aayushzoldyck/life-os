//! Replacing the live database with a backup, in two steps so the user can
//! confirm in between:
//!
//! 1. [`Database::prepare_restore`] checks the backup without changing
//!    anything: it must pass SQLite's integrity check, be a LifeOS database
//!    no newer than this build, and upgrade cleanly. The upgrade happens on
//!    an in-memory copy, never on the backup file itself.
//! 2. [`Database::apply_restore`] copies that checked copy over the live
//!    database with SQLite's backup API. The copy runs as one write
//!    transaction on the live file, so a crash or power cut part-way through
//!    is rolled back by SQLite's journal and leaves the old data intact.
//!    Afterwards the live database is checked again.
//!
//! The command handler saves a safety backup of the current database
//! between the two steps, so a restore can itself be undone.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};

use super::Database;
use super::connection::{LATEST_SCHEMA_VERSION, schema_version};

/// How many records a database holds, to show before and check after a restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contents {
    pub tasks: i64,
    pub notes: i64,
    pub habits: i64,
    pub check_ins: i64,
}

/// A backup that passed every check, upgraded to the current schema and
/// held in memory, ready for [`Database::apply_restore`].
pub struct RestoreCandidate {
    staging: Database,
    pub source: PathBuf,
    /// The backup's schema version before the in-memory upgrade.
    pub source_version: u32,
    pub contents: Contents,
}

impl Database {
    /// Counts the records in each table.
    pub fn contents(&self) -> Result<Contents> {
        self.connection()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM tasks),
                        (SELECT COUNT(*) FROM notes),
                        (SELECT COUNT(*) FROM habits),
                        (SELECT COUNT(*) FROM habit_checkins)",
                [],
                |row| {
                    Ok(Contents {
                        tasks: row.get(0)?,
                        notes: row.get(1)?,
                        habits: row.get(2)?,
                        check_ins: row.get(3)?,
                    })
                },
            )
            .context("Failed to count database records")
    }

    /// Checks `backup` and loads an upgraded copy of it into memory. Neither
    /// the backup file nor the live database is changed.
    pub fn prepare_restore(&self, backup: &Path) -> Result<RestoreCandidate> {
        let backup = std::path::absolute(backup)
            .with_context(|| format!("Invalid backup path {}", backup.display()))?;
        if !backup.is_file() {
            bail!("Backup file {} does not exist", backup.display());
        }
        if let Some(live) = self.file_path()
            && super::backup::is_same_file(&live, &backup)
        {
            bail!(
                "{} is the LifeOS database itself, not a backup",
                backup.display()
            );
        }

        // Read-only, so even a damaged file can't be modified by checking it.
        let source = Connection::open_with_flags(&backup, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("Failed to open backup {}", backup.display()))?;
        check_source(&source)
            .with_context(|| format!("{} is not a usable LifeOS backup", backup.display()))?;
        let source_version = schema_version(&source)?;

        let mut memory =
            Connection::open_in_memory().context("Failed to create in-memory database")?;
        copy_database(&source, &mut memory).context("Failed to read the backup")?;
        drop(source);
        let staging = Database::initialize(memory)
            .context("The backup could not be upgraded to the current LifeOS version")?;
        check_foreign_keys(staging.connection())?;
        let contents = staging.contents()?;

        Ok(RestoreCandidate {
            staging,
            source: backup,
            source_version,
            contents,
        })
    }

    /// Replaces everything in this database with the candidate's data, then
    /// verifies the result. Make a safety backup before calling this.
    pub fn apply_restore(&mut self, candidate: RestoreCandidate) -> Result<()> {
        copy_database(candidate.staging.connection(), self.connection_mut())
            .context("Failed to write the restored data")?;

        let integrity = integrity_check(self.connection())?;
        if integrity != "ok" {
            bail!("The restored database failed SQLite's integrity check: {integrity}");
        }
        let version = schema_version(self.connection())?;
        if version != LATEST_SCHEMA_VERSION {
            bail!(
                "The restored database has schema version {version}, expected {LATEST_SCHEMA_VERSION}"
            );
        }
        let contents = self.contents()?;
        if contents != candidate.contents {
            bail!(
                "The restored database does not match the backup \
                 (expected {:?}, found {contents:?})",
                candidate.contents
            );
        }
        Ok(())
    }
}

/// Integrity, and the `tasks` table every LifeOS database has had since the
/// first version, so an unrelated SQLite file (or an empty one) is refused.
fn check_source(source: &Connection) -> Result<()> {
    let integrity = integrity_check(source)?;
    if integrity != "ok" {
        bail!("it failed SQLite's integrity check: {integrity}");
    }
    let has_tasks: bool = source
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tasks')",
            [],
            |row| row.get(0),
        )
        .context("Failed to inspect the backup's tables")?;
    if !has_tasks {
        bail!("it is not a LifeOS database (it has no tasks table)");
    }
    // Refuses backups from a newer LifeOS before anything else happens.
    schema_version(source)?;
    Ok(())
}

fn check_foreign_keys(connection: &Connection) -> Result<()> {
    let problems: i64 = connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .context("Failed to check the backup's references")?;
    if problems > 0 {
        bail!("The backup has {problems} check-in(s) referring to habits that don't exist");
    }
    Ok(())
}

fn integrity_check(connection: &Connection) -> Result<String> {
    connection
        .pragma_query_value(None, "integrity_check", |row| row.get(0))
        .context("Failed to run SQLite's integrity check")
}

/// Copies every page of `from` into `to` in a single step, which SQLite runs
/// as one write transaction on `to`.
fn copy_database(from: &Connection, to: &mut Connection) -> Result<()> {
    let backup = Backup::new(from, to)?;
    match backup.step(-1)? {
        StepResult::Done => Ok(()),
        StepResult::Busy | StepResult::Locked => bail!(
            "the database is in use by another program (for example another \
             `life` command); try again when it has finished"
        ),
        other => bail!("SQLite stopped the copy early ({other:?})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::TempDirectory;
    use crate::services::{HabitService, NoteService, TaskService};
    use chrono::Local;
    use std::fs;

    fn open_in(directory: &TempDirectory, name: &str) -> Database {
        Database::open(directory.path().join(name)).unwrap()
    }

    fn task_titles(database: &Database) -> Vec<String> {
        TaskService::new(database.connection())
            .list_tasks()
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect()
    }

    fn error_text(result: Result<RestoreCandidate>) -> String {
        format!("{:#}", result.err().expect("prepare_restore should fail"))
    }

    #[test]
    fn restore_replaces_all_data_with_the_backup() {
        let directory = TempDirectory::new("restore-roundtrip");
        let mut live = open_in(&directory, "live.db");
        let tasks = TaskService::new(live.connection());
        tasks.add_task("Kept in backup", None).unwrap();
        NoteService::new(live.connection())
            .add_note("Backed-up note", None)
            .unwrap();
        let habits = HabitService::new(live.connection());
        let reading = habits.add_habit("Reading", None).unwrap();
        habits
            .check_in(reading.id, Local::now().date_naive())
            .unwrap();
        let backup = directory.path().join("backup.db");
        live.backup_to(&backup).unwrap();
        let contents_at_backup = live.contents().unwrap();

        // Changes after the backup, which the restore must undo.
        TaskService::new(live.connection())
            .add_task("Added later", None)
            .unwrap();
        NoteService::new(live.connection()).delete_note(1).unwrap();

        let candidate = live.prepare_restore(&backup).unwrap();
        assert_eq!(candidate.contents, contents_at_backup);
        live.apply_restore(candidate).unwrap();

        assert_eq!(task_titles(&live), ["Kept in backup"]);
        assert_eq!(live.contents().unwrap(), contents_at_backup);
        // The live file keeps working, including after reopening.
        drop(live);
        let reopened = open_in(&directory, "live.db");
        assert_eq!(task_titles(&reopened), ["Kept in backup"]);
        TaskService::new(reopened.connection())
            .add_task("After restore", None)
            .unwrap();
    }

    #[test]
    fn preparing_changes_neither_the_backup_nor_the_live_database() {
        let directory = TempDirectory::new("restore-prepare-readonly");
        let live = open_in(&directory, "live.db");
        TaskService::new(live.connection())
            .add_task("Live", None)
            .unwrap();
        let backup = directory.path().join("backup.db");
        live.backup_to(&backup).unwrap();
        let backup_bytes = fs::read(&backup).unwrap();
        TaskService::new(live.connection())
            .add_task("Live 2", None)
            .unwrap();

        // Prepared but never applied (e.g. the user said no).
        drop(live.prepare_restore(&backup).unwrap());

        assert_eq!(fs::read(&backup).unwrap(), backup_bytes);
        assert_eq!(task_titles(&live), ["Live", "Live 2"]);
    }

    #[test]
    fn an_older_schema_backup_is_upgraded_in_memory_only() {
        let directory = TempDirectory::new("restore-old-schema");
        let backup = directory.path().join("v3.db");
        {
            // A LifeOS database from before completed_at and due dates.
            let connection = Connection::open(&backup).unwrap();
            for sql in [
                include_str!("../../migrations/001_create_tasks.sql"),
                include_str!("../../migrations/002_create_notes.sql"),
                include_str!("../../migrations/003_create_habits.sql"),
            ] {
                connection.execute_batch(sql).unwrap();
            }
            connection.pragma_update(None, "user_version", 3).unwrap();
            connection
                .execute("INSERT INTO tasks (title, completed) VALUES ('Old', 1)", [])
                .unwrap();
        }
        let backup_bytes = fs::read(&backup).unwrap();
        let mut live = open_in(&directory, "live.db");

        let candidate = live.prepare_restore(&backup).unwrap();
        assert_eq!(candidate.source_version, 3);
        live.apply_restore(candidate).unwrap();

        assert_eq!(task_titles(&live), ["Old"]);
        let task = TaskService::new(live.connection()).get_task(1).unwrap();
        assert!(task.completed && task.completed_at.is_some());
        assert_eq!(fs::read(&backup).unwrap(), backup_bytes);
    }

    #[test]
    fn unusable_backups_are_refused_with_clear_reasons() {
        let directory = TempDirectory::new("restore-refused");
        let live = open_in(&directory, "live.db");
        TaskService::new(live.connection())
            .add_task("Precious", None)
            .unwrap();

        let missing = directory.path().join("missing.db");
        assert!(error_text(live.prepare_restore(&missing)).contains("does not exist"));
        assert!(!missing.exists(), "checking must not create the file");

        let text = directory.path().join("notes.txt");
        fs::write(&text, "not a database").unwrap();
        assert!(error_text(live.prepare_restore(&text)).contains("not a usable LifeOS backup"));

        let empty = directory.path().join("empty.db");
        fs::write(&empty, "").unwrap();
        assert!(error_text(live.prepare_restore(&empty)).contains("not a LifeOS database"));

        let foreign = directory.path().join("photos.db");
        Connection::open(&foreign)
            .unwrap()
            .execute_batch("CREATE TABLE photos (id INTEGER PRIMARY KEY);")
            .unwrap();
        assert!(error_text(live.prepare_restore(&foreign)).contains("no tasks table"));

        let newer = directory.path().join("newer.db");
        live.backup_to(&newer).unwrap();
        Connection::open(&newer)
            .unwrap()
            .pragma_update(None, "user_version", LATEST_SCHEMA_VERSION + 1)
            .unwrap();
        assert!(error_text(live.prepare_restore(&newer)).contains("newer than this LifeOS build"));

        let live_path = directory.path().join("live.db");
        assert!(
            error_text(live.prepare_restore(&live_path)).contains("is the LifeOS database itself")
        );

        assert_eq!(task_titles(&live), ["Precious"]);
    }

    #[test]
    fn a_backup_with_broken_references_is_refused() {
        let directory = TempDirectory::new("restore-broken-fk");
        let live = open_in(&directory, "live.db");
        let backup = directory.path().join("broken.db");
        live.backup_to(&backup).unwrap();
        // A check-in for a habit that doesn't exist, written with foreign
        // key enforcement switched off, as another tool might have done.
        Connection::open(&backup)
            .unwrap()
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO habit_checkins (habit_id, completed_on) VALUES (99, '2026-11-01');",
            )
            .unwrap();

        assert!(error_text(live.prepare_restore(&backup)).contains("habits that don't exist"));
    }

    #[test]
    fn a_corrupted_backup_is_refused_and_nothing_changes() {
        let directory = TempDirectory::new("restore-corrupt");
        let live = open_in(&directory, "live.db");
        let notes = NoteService::new(live.connection());
        // Enough rows to span many pages, so damage lands inside table data.
        for index in 0..200 {
            notes
                .add_note(&format!("Note {index} {}", "x".repeat(200)), None)
                .unwrap();
        }
        let backup = directory.path().join("backup.db");
        live.backup_to(&backup).unwrap();
        let mut bytes = fs::read(&backup).unwrap();
        // Keep the 100-byte header valid, scramble pages 2 onwards.
        let page_size = 4096;
        for byte in &mut bytes[page_size + 8..page_size * 6] {
            *byte = 0xA5;
        }
        fs::write(&backup, &bytes).unwrap();

        let message = error_text(live.prepare_restore(&backup));

        assert!(message.contains("not a usable LifeOS backup"), "{message}");
        assert_eq!(
            fs::read(&backup).unwrap(),
            bytes,
            "the backup is not touched"
        );
        assert_eq!(live.contents().unwrap().notes, 200);
    }

    #[test]
    fn a_locked_database_during_replacement_is_left_unchanged() {
        let directory = TempDirectory::new("restore-locked");
        let mut live = open_in(&directory, "live.db");
        TaskService::new(live.connection())
            .add_task("Before backup", None)
            .unwrap();
        let backup = directory.path().join("backup.db");
        live.backup_to(&backup).unwrap();
        TaskService::new(live.connection())
            .add_task("After backup", None)
            .unwrap();
        let candidate = live.prepare_restore(&backup).unwrap();

        // Another process is writing to the live database the whole time.
        live.connection()
            .busy_timeout(std::time::Duration::from_millis(50))
            .unwrap();
        let other_process = Connection::open(directory.path().join("live.db")).unwrap();
        other_process.execute_batch("BEGIN IMMEDIATE").unwrap();

        let message = format!("{:#}", live.apply_restore(candidate).unwrap_err());
        drop(other_process); // ends its transaction

        assert!(message.contains("in use by another program"), "{message}");
        assert_eq!(task_titles(&live), ["Before backup", "After backup"]);
        let integrity = integrity_check(live.connection()).unwrap();
        assert_eq!(integrity, "ok");
    }
}
