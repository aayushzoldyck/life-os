//! Consistent backups of the open database, using SQLite's `VACUUM INTO`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::NaiveDateTime;
use rusqlite::{Connection, OpenFlags, params};

use super::Database;

impl Database {
    /// The absolute path of the database file, or `None` for an in-memory database.
    pub fn file_path(&self) -> Option<PathBuf> {
        self.connection()
            .path()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
    }

    /// A new, timestamped backup path such as
    /// `...\LifeOS\backups\lifeos-backup-2026-11-27-20-15-00.db`: in
    /// `backup_dir` when one is configured, otherwise in a `backups` folder
    /// next to the database file. `prefix` starts the file name.
    pub fn default_backup_path(
        &self,
        backup_dir: Option<&Path>,
        prefix: &str,
        now: NaiveDateTime,
    ) -> Result<PathBuf> {
        let first_choice = match backup_dir {
            Some(folder) => folder.join(backup_file_name(prefix, now)),
            None => {
                let database_path = self
                    .file_path()
                    .context("An in-memory database has no default backup location")?;
                default_backup_path_for(&database_path, prefix, now)
            }
        };
        Ok(first_unused(first_choice))
    }

    /// Writes a complete, consistent copy of the database to `destination`
    /// and returns the backup's absolute path.
    ///
    /// - Existing files are never overwritten; that is an error.
    /// - Missing parent folders are created.
    /// - The copy is made by SQLite from a single read snapshot, so it is
    ///   consistent even if another LifeOS process is writing at the time
    ///   (it waits up to the connection's busy timeout for a write to finish).
    /// - The finished backup is opened and checked with `PRAGMA integrity_check`.
    pub fn backup_to(&self, destination: &Path) -> Result<PathBuf> {
        let destination = std::path::absolute(destination)
            .with_context(|| format!("Invalid backup destination {}", destination.display()))?;

        self.reject_existing_destination(&destination)?;
        create_parent_directory(&destination)?;
        self.write_backup(&destination)?;
        verify_backup(&destination)?;

        Ok(destination)
    }

    /// Refuses any destination that already exists, explaining why.
    fn reject_existing_destination(&self, destination: &Path) -> Result<()> {
        let exists = destination.try_exists().with_context(|| {
            format!("Cannot check backup destination {}", destination.display())
        })?;
        if !exists {
            return Ok(());
        }

        if let Some(source) = self.file_path()
            && is_same_file(&source, destination)
        {
            bail!(
                "Backup destination {} is the LifeOS database itself. Choose a different file.",
                destination.display()
            );
        }
        if destination.is_dir() {
            bail!(
                "Backup destination {} is a folder. Give a file path instead, \
                 for example {}",
                destination.display(),
                destination.join("lifeos-backup.db").display()
            );
        }
        bail!(
            "Backup destination {} already exists. LifeOS never overwrites files; \
             choose a new file name.",
            destination.display()
        )
    }

    fn write_backup(&self, destination: &Path) -> Result<()> {
        // SQLite needs the path as text. Windows paths are almost always
        // valid Unicode, but if not, fail clearly instead of guessing.
        let destination_text = destination.to_str().with_context(|| {
            format!(
                "Backup path {} contains characters SQLite cannot accept",
                destination.display()
            )
        })?;

        // `VACUUM INTO` accepts the file name as a bound parameter, so spaces
        // or quotes in the path need no escaping. It also refuses to write
        // into an existing non-empty file, which backs up our own check above.
        self.connection()
            .execute("VACUUM INTO ?1", params![destination_text])
            .with_context(|| format!("Failed to write backup {}", destination.display()))?;

        Ok(())
    }
}

/// `<database folder>\backups\<prefix>-YYYY-MM-DD-HH-MM-SS.db`.
fn default_backup_path_for(database_path: &Path, prefix: &str, now: NaiveDateTime) -> PathBuf {
    let database_folder = database_path.parent().unwrap_or(Path::new(""));

    database_folder
        .join("backups")
        .join(backup_file_name(prefix, now))
}

/// `path` if nothing exists there yet, otherwise the first free one of
/// `<name>-2.db`, `<name>-3.db`, ... so two backups made within the same
/// second both succeed. (`backup_to` still refuses to overwrite, should
/// another process take the name in between.)
fn first_unused(path: PathBuf) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut candidate = path.clone();
    let mut number = 2;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{stem}-{number}.db"));
        number += 1;
    }
    candidate
}

/// `<prefix>-YYYY-MM-DD-HH-MM-SS.db`.
fn backup_file_name(prefix: &str, now: NaiveDateTime) -> String {
    format!("{prefix}-{}.db", now.format("%Y-%m-%d-%H-%M-%S"))
}

/// True when both paths lead to the same existing file, even if they are
/// spelled differently (e.g. different letter case, or `.` / `..` segments).
pub(super) fn is_same_file(first: &Path, second: &Path) -> bool {
    match (fs::canonicalize(first), fs::canonicalize(second)) {
        (Ok(first), Ok(second)) => first == second,
        _ => false,
    }
}

fn create_parent_directory(destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create backup directory {}", parent.display()))?;
    }
    Ok(())
}

/// Opens the finished backup read-only and runs SQLite's full integrity check.
fn verify_backup(destination: &Path) -> Result<()> {
    let verify = || -> rusqlite::Result<String> {
        let backup = Connection::open_with_flags(destination, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        backup.pragma_query_value(None, "integrity_check", |row| row.get(0))
    };

    let result = verify().with_context(|| {
        format!(
            "Backup was written to {} but could not be verified",
            destination.display()
        )
    })?;
    if result != "ok" {
        bail!(
            "Backup was written to {} but failed SQLite's integrity check: {result}",
            destination.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::TempDirectory;
    use crate::services::{HabitService, NoteService, TaskService};
    use chrono::{Local, NaiveDate};

    /// A database on disk inside `directory`, holding one of each kind of record.
    fn populated_database(directory: &TempDirectory) -> Database {
        let database = Database::open(directory.path().join("source.db")).unwrap();
        let tasks = TaskService::new(database.connection());
        let notes = NoteService::new(database.connection());
        let habits = HabitService::new(database.connection());

        tasks.add_task("Study Rust", None).unwrap();
        tasks.add_task("Write tests", None).unwrap();
        tasks.complete_task(1).unwrap();
        notes.add_note("Backup me", Some("Important")).unwrap();
        let reading = habits.add_habit("Reading", Some("20 pages")).unwrap();
        habits
            .check_in(reading.id, Local::now().date_naive())
            .unwrap();
        let old = habits.add_habit("Old habit", None).unwrap();
        habits.archive_habit(old.id).unwrap();

        database
    }

    fn error_message(result: Result<PathBuf>) -> String {
        format!("{:#}", result.expect_err("backup should fail"))
    }

    fn schema_version(connection: &Connection) -> u32 {
        connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn backup_contains_all_tasks_notes_habits_and_check_ins() {
        let directory = TempDirectory::new("backup-contents");
        let source = populated_database(&directory);
        let destination = directory.path().join("backup.db");

        let written = source.backup_to(&destination).unwrap();

        assert_eq!(written, destination);
        let backup = Database::open(&destination).unwrap();
        let (source_db, backup_db) = (source.connection(), backup.connection());
        assert_eq!(
            TaskService::new(backup_db).list_tasks().unwrap(),
            TaskService::new(source_db).list_tasks().unwrap()
        );
        assert_eq!(
            NoteService::new(backup_db).list_notes().unwrap(),
            NoteService::new(source_db).list_notes().unwrap()
        );
        let today = Local::now().date_naive();
        for id in [1, 2] {
            // Includes the archived habit and the check-in history.
            assert_eq!(
                HabitService::new(backup_db)
                    .habit_summary(id, today)
                    .unwrap(),
                HabitService::new(source_db)
                    .habit_summary(id, today)
                    .unwrap()
            );
        }
    }

    #[test]
    fn backup_is_a_valid_sqlite_database_with_the_same_schema_version() {
        let directory = TempDirectory::new("backup-valid");
        let source = populated_database(&directory);
        let destination = directory.path().join("backup.db");

        source.backup_to(&destination).unwrap();

        // Opened read-only with plain SQLite, so LifeOS cannot "repair" it.
        let backup =
            Connection::open_with_flags(&destination, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let integrity: String = backup
            .pragma_query_value(None, "integrity_check", |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        assert_eq!(schema_version(&backup), schema_version(source.connection()));
    }

    #[test]
    fn existing_destination_is_not_overwritten() {
        let directory = TempDirectory::new("backup-existing");
        let source = populated_database(&directory);
        let destination = directory.path().join("precious.db");
        fs::write(&destination, "an older backup").unwrap();

        let message = error_message(source.backup_to(&destination));

        assert!(message.contains("already exists"));
        assert!(message.contains(&destination.display().to_string()));
        assert_eq!(fs::read_to_string(&destination).unwrap(), "an older backup");
    }

    #[test]
    fn existing_folder_is_rejected_as_destination() {
        let directory = TempDirectory::new("backup-folder");
        let source = populated_database(&directory);

        let message = error_message(source.backup_to(directory.path()));

        assert!(message.contains("is a folder"));
    }

    #[test]
    fn invalid_destination_returns_clear_error() {
        let directory = TempDirectory::new("backup-invalid");
        let source = populated_database(&directory);
        // A plain file where the backup's parent folder would have to be.
        let blocker = directory.path().join("not-a-folder");
        fs::write(&blocker, "a file").unwrap();

        let message = error_message(source.backup_to(&blocker.join("backup.db")));

        assert!(message.contains("Failed to create backup directory"));
        assert!(message.contains(&blocker.display().to_string()));
    }

    #[test]
    fn backing_up_onto_the_source_database_is_rejected() {
        let directory = TempDirectory::new("backup-same-file");
        let source = populated_database(&directory);
        let source_path = directory.path().join("source.db");
        // The same file, spelled differently.
        let disguised = directory.path().join(".").join("source.db");

        for destination in [&source_path, &disguised] {
            let message = error_message(source.backup_to(destination));
            assert!(message.contains("is the LifeOS database itself"));
        }
        assert_eq!(
            TaskService::new(source.connection())
                .list_tasks()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn missing_parent_folders_are_created_even_with_spaces() {
        let directory = TempDirectory::new("backup-nested");
        let source = populated_database(&directory);
        let destination = directory
            .path()
            .join("My Backups")
            .join("2026 November")
            .join("life os backup.db");

        source.backup_to(&destination).unwrap();

        assert!(destination.is_file());
        let backup = Database::open(&destination).unwrap();
        assert_eq!(
            TaskService::new(backup.connection())
                .list_tasks()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn source_database_stays_usable_and_independent_after_backup() {
        let directory = TempDirectory::new("backup-source-usable");
        let source = populated_database(&directory);
        let destination = directory.path().join("backup.db");

        source.backup_to(&destination).unwrap();
        let tasks = TaskService::new(source.connection());
        tasks.add_task("Added after backup", None).unwrap();

        assert_eq!(tasks.list_tasks().unwrap().len(), 3);
        let backup = Database::open(&destination).unwrap();
        assert_eq!(
            TaskService::new(backup.connection())
                .list_tasks()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn default_backup_path_is_timestamped_in_a_backups_folder_next_to_the_database() {
        let now = NaiveDate::from_ymd_opt(2026, 1, 5)
            .unwrap()
            .and_hms_opt(9, 7, 3)
            .unwrap();
        let database_path = Path::new(r"C:\Users\me\AppData\Local\LifeOS\lifeos.db");

        let backup_path = default_backup_path_for(database_path, "lifeos-backup", now);

        assert_eq!(
            backup_path,
            Path::new(r"C:\Users\me\AppData\Local\LifeOS")
                .join("backups")
                .join("lifeos-backup-2026-01-05-09-07-03.db")
        );
    }

    #[test]
    fn default_backup_path_uses_the_open_database_location() {
        let directory = TempDirectory::new("backup-default-path");
        let source = populated_database(&directory);
        let now = Local::now().naive_local();

        let backup_path = source
            .default_backup_path(None, "lifeos-backup", now)
            .unwrap();

        let backups_folder = backup_path.parent().unwrap();
        assert_eq!(backups_folder.file_name().unwrap(), "backups");
        assert!(is_same_file(
            backups_folder.parent().unwrap(),
            directory.path()
        ));
        let file_name = backup_path.file_name().unwrap().to_string_lossy();
        assert!(file_name.starts_with("lifeos-backup-") && file_name.ends_with(".db"));
    }

    #[test]
    fn default_backup_path_never_reuses_an_existing_name() {
        let directory = TempDirectory::new("backup-same-second");
        let source = populated_database(&directory);
        let now = Local::now().naive_local();
        let backups = directory.path().join("backups");

        let mut written = Vec::new();
        for _ in 0..3 {
            let path = source
                .default_backup_path(Some(&backups), "lifeos-backup", now)
                .unwrap();
            written.push(source.backup_to(&path).unwrap());
        }

        let stem = backup_file_name("lifeos-backup", now).replace(".db", "");
        assert_eq!(
            written,
            [
                backups.join(format!("{stem}.db")),
                backups.join(format!("{stem}-2.db")),
                backups.join(format!("{stem}-3.db")),
            ]
        );
    }

    #[test]
    fn in_memory_database_has_no_default_backup_path() {
        let database = Database::in_memory().unwrap();

        assert!(
            database
                .default_backup_path(None, "lifeos-backup", Local::now().naive_local())
                .is_err()
        );
    }
}
