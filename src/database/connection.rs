use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Schema files in the order they must be applied. Only ever append to
/// this list: the position of a migration is its version number.
///
/// Databases created before version tracking existed report version 0, so
/// 001 and 002 run again on them. That is safe because they only use
/// `CREATE ... IF NOT EXISTS`, which leaves existing tables and data alone.
const MIGRATIONS: [(&str, &str); 3] = [
    (
        "001_create_tasks",
        include_str!("../../migrations/001_create_tasks.sql"),
    ),
    (
        "002_create_notes",
        include_str!("../../migrations/002_create_notes.sql"),
    ),
    (
        "003_create_habits",
        include_str!("../../migrations/003_create_habits.sql"),
    ),
];

/// The schema version a fully migrated database has.
const LATEST_SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub struct Database {
    connection: Connection,
}

impl Database {
    /// Opens (or creates) the database file at `path` and brings its schema
    /// up to date. Every error message names the path involved.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create database directory {}", parent.display())
            })?;
        }

        let connection = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite database {}", path.display()))?;

        Self::initialize(connection)
            .with_context(|| format!("Failed to initialize database {}", path.display()))
    }

    /// Opens the user's database at the location chosen by
    /// [`resolve_database_path`], based on the environment.
    pub fn open_default() -> Result<Self> {
        let database_path =
            resolve_database_path(env::var_os("LIFEOS_DB"), env::var_os("LOCALAPPDATA"))?;

        Self::open(database_path)
    }

    /// Opens a fresh, empty database that lives only in memory.
    /// Only compiled for tests, so the real app can never use it by mistake.
    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        let connection =
            Connection::open_in_memory().context("Failed to create in-memory database")?;

        Self::initialize(connection)
    }

    /// Borrows the underlying SQLite connection for repositories.
    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    fn initialize(mut connection: Connection) -> Result<Self> {
        connection
            .busy_timeout(Duration::from_secs(5))
            .context("Failed to configure SQLite busy timeout")?;

        enable_foreign_keys(&connection)?;
        run_migrations(&mut connection)?;

        Ok(Self { connection })
    }
}

/// Decides where the database file lives, given the values of the
/// `LIFEOS_DB` and `LOCALAPPDATA` environment variables (`None` if unset):
///
/// 1. `LIFEOS_DB`, if set and not empty, is the database file path.
/// 2. Otherwise `%LOCALAPPDATA%\LifeOS\lifeos.db`, if `LOCALAPPDATA` is set
///    and not empty.
/// 3. Otherwise an error. It never falls back to the current directory,
///    because that would silently scatter data across folders.
///
/// The values are passed in rather than read here, so tests can check every
/// case without changing the real environment.
fn resolve_database_path(
    lifeos_db: Option<OsString>,
    local_app_data: Option<OsString>,
) -> Result<PathBuf> {
    if let Some(path) = lifeos_db.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }

    // An empty LOCALAPPDATA would give the relative path `LifeOS\lifeos.db`,
    // i.e. the current directory, so it counts as missing too.
    if let Some(directory) = local_app_data.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("LifeOS").join("lifeos.db"));
    }

    bail!(
        "Cannot decide where to store the LifeOS database: neither LIFEOS_DB nor \
         LOCALAPPDATA is set. Set LIFEOS_DB to the full path of a database file."
    )
}

/// SQLite ignores `REFERENCES` constraints unless foreign key enforcement is
/// switched on, and the setting only lasts for one connection.
fn enable_foreign_keys(connection: &Connection) -> Result<()> {
    connection
        .pragma_update(None, "foreign_keys", true)
        .context("Failed to enable SQLite foreign keys")?;

    // The pragma silently does nothing in some situations, so check it.
    let enabled: bool = connection
        .pragma_query_value(None, "foreign_keys", |row| row.get(0))
        .context("Failed to read SQLite foreign key setting")?;
    if !enabled {
        bail!("SQLite foreign key enforcement could not be enabled");
    }

    Ok(())
}

/// Applies every migration this database has not recorded yet.
///
/// `PRAGMA user_version` (an integer SQLite keeps in the file header) stores
/// how many migrations have been applied. Each migration and its version bump
/// run in one transaction, so a migration is either fully applied and
/// recorded, or not applied at all.
fn run_migrations(connection: &mut Connection) -> Result<()> {
    let applied: u32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("Failed to read database schema version")?;
    let latest = LATEST_SCHEMA_VERSION;

    if applied > latest {
        bail!(
            "Database schema version {applied} is newer than this LifeOS build supports \
             ({latest}). Please update LifeOS."
        );
    }

    // Version N means "migrations 1 to N are applied"; migration N is MIGRATIONS[N - 1].
    for version in (applied + 1)..=latest {
        let (name, sql) = MIGRATIONS[version as usize - 1];
        let transaction = connection
            .transaction()
            .context("Failed to start migration transaction")?;

        transaction
            .execute_batch(sql)
            .with_context(|| format!("Failed to apply database migration {name}"))?;
        transaction
            .pragma_update(None, "user_version", version)
            .with_context(|| format!("Failed to record database migration {name}"))?;
        transaction
            .commit()
            .with_context(|| format!("Failed to commit database migration {name}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::TempDatabaseFile;

    fn schema_version(connection: &Connection) -> u32 {
        connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn new_database_applies_all_migrations_and_enables_foreign_keys() {
        let database = Database::in_memory().unwrap();

        assert_eq!(schema_version(database.connection()), LATEST_SCHEMA_VERSION);
        let foreign_keys: bool = database
            .connection()
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert!(foreign_keys);
    }

    #[test]
    fn upgrading_an_unversioned_database_keeps_existing_data() {
        let temp_file = TempDatabaseFile::new("legacy-upgrade");

        // Recreate a database as LifeOS made it before version tracking:
        // tasks and notes tables with data, and user_version still 0.
        {
            let connection = Connection::open(temp_file.path()).unwrap();
            connection.execute_batch(MIGRATIONS[0].1).unwrap();
            connection.execute_batch(MIGRATIONS[1].1).unwrap();
            connection
                .execute(
                    "INSERT INTO tasks (title, completed) VALUES ('Old task', 1)",
                    [],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO notes (title, content) VALUES ('Old note', 'Body')",
                    [],
                )
                .unwrap();
        }

        let database = Database::open(temp_file.path()).unwrap();
        let connection = database.connection();

        assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
        let task: (String, bool) = connection
            .query_row("SELECT title, completed FROM tasks", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(task, ("Old task".to_string(), true));
        let note_content: String = connection
            .query_row("SELECT content FROM notes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(note_content, "Body");
        let habit_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM habits", [], |row| row.get(0))
            .unwrap();
        assert_eq!(habit_count, 0);
    }

    #[test]
    fn refuses_database_from_a_newer_version() {
        let temp_file = TempDatabaseFile::new("newer-version");
        {
            let connection = Connection::open(temp_file.path()).unwrap();
            connection
                .pragma_update(None, "user_version", LATEST_SCHEMA_VERSION + 1)
                .unwrap();
        }

        let message = open_error_message(temp_file.path());

        assert!(message.contains("newer than this LifeOS build"));
        assert!(message.contains(&temp_file.path().display().to_string()));
    }

    // ---- database path resolution ----

    fn os(value: &str) -> Option<OsString> {
        Some(OsString::from(value))
    }

    fn default_path_under(local_app_data: &str) -> PathBuf {
        PathBuf::from(local_app_data)
            .join("LifeOS")
            .join("lifeos.db")
    }

    #[test]
    fn lifeos_db_is_used_when_set() {
        let path = resolve_database_path(os(r"E:\LifeOSData\lifeos.db"), None).unwrap();

        assert_eq!(path, PathBuf::from(r"E:\LifeOSData\lifeos.db"));
    }

    #[test]
    fn local_app_data_is_used_when_lifeos_db_is_absent() {
        let path = resolve_database_path(None, os(r"C:\Users\me\AppData\Local")).unwrap();

        assert_eq!(path, default_path_under(r"C:\Users\me\AppData\Local"));
    }

    #[test]
    fn empty_lifeos_db_is_ignored() {
        let path = resolve_database_path(os(""), os(r"C:\Users\me\AppData\Local")).unwrap();

        assert_eq!(path, default_path_under(r"C:\Users\me\AppData\Local"));
    }

    #[test]
    fn lifeos_db_takes_precedence_over_local_app_data() {
        let path = resolve_database_path(
            os(r"E:\LifeOSData\lifeos.db"),
            os(r"C:\Users\me\AppData\Local"),
        )
        .unwrap();

        assert_eq!(path, PathBuf::from(r"E:\LifeOSData\lifeos.db"));
    }

    #[test]
    fn missing_locations_are_an_error_not_the_current_directory() {
        let neither_set = resolve_database_path(None, None);
        let both_empty = resolve_database_path(os(""), os(""));

        for result in [neither_set, both_empty] {
            let message = result.expect_err("resolution should fail").to_string();
            assert!(message.contains("LIFEOS_DB"));
        }
    }

    // ---- errors name the database path ----

    /// Opens `path`, expecting failure, and returns the whole error chain
    /// (`{:#}` joins every cause with ": ").
    fn open_error_message(path: &Path) -> String {
        let error = Database::open(path).err().expect("opening should fail");
        format!("{error:#}")
    }

    #[test]
    fn directory_creation_error_names_the_directory() {
        // A plain file where the database's parent directory should be.
        let blocker = TempDatabaseFile::new("not-a-directory");
        fs::write(blocker.path(), "a file, not a folder").unwrap();

        let message = open_error_message(&blocker.path().join("lifeos.db"));

        assert!(message.contains("Failed to create database directory"));
        assert!(message.contains(&blocker.path().display().to_string()));
    }

    #[cfg(windows)]
    #[test]
    fn open_error_names_the_database_file() {
        // `?` is not allowed in Windows file names, so SQLite cannot open it
        // (and nothing gets created).
        let path = std::env::temp_dir().join("lifeos-test-invalid?name.db");

        let message = open_error_message(&path);

        assert!(message.contains("Failed to open SQLite database"));
        assert!(message.contains(&path.display().to_string()));
    }

    #[test]
    fn initialization_error_names_the_database_file_and_keeps_the_cause() {
        let temp_file = TempDatabaseFile::new("not-a-database");
        fs::write(temp_file.path(), "this is not an SQLite file").unwrap();

        let message = open_error_message(temp_file.path());

        assert!(message.contains("Failed to initialize database"));
        assert!(message.contains(&temp_file.path().display().to_string()));
        // The underlying SQLite error is still part of the chain.
        assert!(message.contains("not a database"));
    }
}
