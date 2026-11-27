//! Helpers shared by tests. Only compiled for `cargo test`.

use std::path::{Path, PathBuf};

/// A database file path in the system temp folder.
///
/// The file (and any SQLite side files) is deleted when this value is
/// dropped, so cleanup happens even if an assertion fails.
pub struct TempDatabaseFile(PathBuf);

impl TempDatabaseFile {
    /// `name` must be unique per test, because tests run in parallel.
    pub fn new(name: &str) -> Self {
        let file_name = format!("lifeos-test-{}-{name}.db", std::process::id());
        Self(std::env::temp_dir().join(file_name))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDatabaseFile {
    fn drop(&mut self) {
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let mut path = self.0.clone().into_os_string();
            path.push(suffix);
            // The file may not exist (e.g. no journal was left behind).
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A fresh, empty folder in the system temp folder. The folder and
/// everything in it are deleted when this value is dropped.
pub struct TempDirectory(PathBuf);

impl TempDirectory {
    /// `name` must be unique per test, because tests run in parallel.
    /// It deliberately contains a space to exercise path handling.
    pub fn new(name: &str) -> Self {
        let folder_name = format!("lifeos-test-{}-{name} dir", std::process::id());
        let path = std::env::temp_dir().join(folder_name);
        // Start clean in case an earlier crashed run left it behind.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("creating a test folder should succeed");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder is harmless.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Pretends habit `id` was created `days` days ago, so completion rates
/// can be tested over a realistic period.
pub fn backdate_habit(database: &super::Database, id: i64, days: u32) {
    database
        .connection()
        .execute(
            "UPDATE habits
             SET created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2)
             WHERE id = ?1",
            rusqlite::params![id, format!("-{days} days")],
        )
        .expect("backdating a test habit should succeed");
}

/// Converts a local date-time to the UTC text format LifeOS stores,
/// e.g. `2026-11-27T08:30:00.000Z`.
pub fn utc_text(local: chrono::NaiveDateTime) -> String {
    use chrono::TimeZone;

    chrono::Local
        .from_local_datetime(&local)
        .single()
        .expect("test times must not fall in a daylight-saving gap")
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// Rewrites task `id` as if it had been created at `created` and completed
/// at `completed` (`None` = pending), both given as *local* date-times.
/// `updated_at` is set to the later of the two.
pub fn set_task_times(
    database: &super::Database,
    id: i64,
    created: chrono::NaiveDateTime,
    completed: Option<chrono::NaiveDateTime>,
) {
    let created_at = utc_text(created);
    let completed_at = completed.map(utc_text);
    let updated_at = completed_at.clone().unwrap_or_else(|| created_at.clone());

    database
        .connection()
        .execute(
            "UPDATE tasks
             SET created_at = ?2, updated_at = ?3, completed_at = ?4, completed = ?5
             WHERE id = ?1",
            rusqlite::params![
                id,
                created_at,
                updated_at,
                completed_at,
                completed.is_some()
            ],
        )
        .expect("setting test task times should succeed");
}
