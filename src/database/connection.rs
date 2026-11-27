use anyhow::{Context, Result, bail};
use rusqlite::{Connection, TransactionBehavior};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Schema files in the order they must be applied. Only ever append to
/// this list: the position of a migration is its version number.
///
/// Databases created before version tracking existed report version 0, so
/// 001 and 002 run again on them. That is safe because they only use
/// `CREATE ... IF NOT EXISTS`, which leaves existing tables and data alone.
const MIGRATIONS: [(&str, &str); 5] = [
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
    (
        "004_add_tasks_completed_at",
        include_str!("../../migrations/004_add_tasks_completed_at.sql"),
    ),
    (
        "005_add_tasks_due_date",
        include_str!("../../migrations/005_add_tasks_due_date.sql"),
    ),
];

/// The schema version a fully migrated database has.
pub(super) const LATEST_SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub struct Database {
    connection: Connection,
}

impl Database {
    /// Opens (or creates) the database file at `path` and brings its schema
    /// up to date. Every error message names the path involved.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        // SQLite treats ":memory:" and names starting with "file:" specially
        // (an in-memory database, or a URI that can also mean one): the
        // command would report success and the data would vanish. An
        // absolute path is always an ordinary file name.
        let path = &std::path::absolute(path.as_ref())
            .with_context(|| format!("Invalid database path {}", path.as_ref().display()))?;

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

    pub(super) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    pub(super) fn initialize(mut connection: Connection) -> Result<Self> {
        connection
            .busy_timeout(Duration::from_secs(5))
            .context("Failed to configure SQLite busy timeout")?;

        enable_foreign_keys(&connection)?;
        let applied = run_migrations(&mut connection)?;
        if applied > 0 {
            crate::diagnostics::log(|| format!("Applied {applied} database migration(s)"));
        }

        Ok(Self { connection })
    }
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
///
/// The version is re-read inside an IMMEDIATE (write-locked) transaction
/// before each migration, so when two LifeOS processes open a database that
/// needs upgrading at the same moment, the second one waits and then sees the
/// first one's work instead of applying the same migration twice.
///
/// Returns how many migrations this call applied (0 if another process had
/// already applied them).
fn run_migrations(connection: &mut Connection) -> Result<u32> {
    // Fast path: an up-to-date database needs no write lock at all.
    if schema_version(connection)? == LATEST_SCHEMA_VERSION {
        return Ok(0);
    }
    // The version read above is already stale if another process migrates
    // now. Tests pause here to make exactly that happen.
    #[cfg(test)]
    test_hooks::after_version_read();

    let mut applied_here = 0;
    loop {
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start migration transaction")?;
        let applied = schema_version(&transaction)?;
        if applied == LATEST_SCHEMA_VERSION {
            return Ok(applied_here); // dropping the unchanged transaction rolls it back
        }
        // Before changing anything, make sure this really is a LifeOS
        // database at the version it claims. Only reads; on failure the
        // unchanged transaction is rolled back.
        check_lifeos_schema(&transaction, applied)?;

        // Version N means "migrations 1 to N are applied"; migration N is MIGRATIONS[N - 1].
        let (name, sql) = MIGRATIONS[applied as usize];
        crate::diagnostics::log(|| format!("Applying database migration {name}"));
        transaction
            .execute_batch(sql)
            .with_context(|| format!("Failed to apply database migration {name}"))?;
        transaction
            .pragma_update(None, "user_version", applied + 1)
            .with_context(|| format!("Failed to record database migration {name}"))?;
        transaction
            .commit()
            .with_context(|| format!("Failed to commit database migration {name}"))?;
        applied_here += 1;
    }
}

/// Lets a test run code at a chosen point inside `run_migrations`, on the
/// calling thread only, so parallel tests are unaffected.
#[cfg(test)]
pub(super) mod test_hooks {
    use std::cell::RefCell;

    thread_local! {
        static AFTER_VERSION_READ: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
    }

    /// Runs `hook` once, the next time this thread's `run_migrations` has
    /// read the schema version and found migrations to apply.
    pub fn set_after_version_read(hook: impl FnOnce() + 'static) {
        AFTER_VERSION_READ.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    }

    pub(super) fn after_version_read() {
        if let Some(hook) = AFTER_VERSION_READ.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
    }
}

/// The database's schema version. Fails if it is newer than this build.
pub(super) fn schema_version(connection: &Connection) -> Result<u32> {
    let version: u32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("Failed to read database schema version")?;
    if version > LATEST_SCHEMA_VERSION {
        bail!(
            "Database schema version {version} is newer than this LifeOS build supports \
             ({LATEST_SCHEMA_VERSION}). Please update LifeOS."
        );
    }
    Ok(version)
}

/// The tables and columns each migration creates, keyed by the schema
/// version that migration produces. Taken from `migrations/00N_*.sql`;
/// append a row whenever a migration adds a table or column.
const EXPECTED_SCHEMA: [(u32, &str, &[&str]); 6] = [
    (
        1,
        "tasks",
        &["id", "title", "completed", "created_at", "updated_at"],
    ),
    (
        2,
        "notes",
        &["id", "title", "content", "created_at", "updated_at"],
    ),
    (
        3,
        "habits",
        &["id", "name", "description", "archived", "created_at"],
    ),
    (
        3,
        "habit_checkins",
        &["id", "habit_id", "completed_on", "created_at"],
    ),
    (4, "tasks", &["completed_at"]),
    (5, "tasks", &["due_date"]),
];

/// Fails unless the database has every table and column a LifeOS database
/// at `version` must have, so another program's SQLite file is never
/// migrated, whatever its `user_version` says. Only reads the schema.
///
/// Version 0 means either a brand-new empty file (nothing to check) or a
/// LifeOS database from before version tracking, which always had at least
/// the version-1 `tasks` table.
fn check_lifeos_schema(connection: &Connection, version: u32) -> Result<()> {
    let required_version = if version == 0 {
        let user_tables: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
                [],
                |row| row.get(0),
            )
            .context("Failed to inspect database tables")?;
        if user_tables == 0 {
            return Ok(());
        }
        1
    } else {
        version
    };

    for (since, table, columns) in EXPECTED_SCHEMA {
        if since > required_version {
            continue;
        }
        let present: Vec<String> = connection
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .and_then(|mut statement| {
                statement
                    .query_map([table], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .context("Failed to inspect database tables")?;

        let problem = if present.is_empty() {
            Some(format!("it has no `{table}` table"))
        } else {
            columns
                .iter()
                .find(|column| !present.iter().any(|name| name == *column))
                .map(|column| format!("its `{table}` table has no `{column}` column"))
        };
        if let Some(problem) = problem {
            bail!(
                "This file is an SQLite database but not a LifeOS database (schema \
                 version {version}, but {problem}), so LifeOS left it unchanged. \
                 Point LIFEOS_DB (or --db) at a LifeOS database file."
            );
        }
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
    fn migration_004_adds_completed_at_without_changing_existing_tasks() {
        let temp_file = TempDatabaseFile::new("migration-004");

        // A version-3 database (before completed_at) with known rows,
        // including a gap in the IDs.
        {
            let connection = Connection::open(temp_file.path()).unwrap();
            for (_, sql) in &MIGRATIONS[..3] {
                connection.execute_batch(sql).unwrap();
            }
            connection.pragma_update(None, "user_version", 3).unwrap();
            connection
                .execute_batch(
                    "INSERT INTO tasks (id, title, completed, created_at, updated_at) VALUES
                     (1, 'Pending task', 0, '2026-11-01T08:00:00.000Z', '2026-11-01T08:00:00.000Z'),
                     (2, 'Done task',    1, '2026-11-02T08:00:00.000Z', '2026-11-03T09:30:00.000Z'),
                     (7, 'Late ID',      1, '2026-11-04T08:00:00.000Z', '2026-11-05T10:00:00.000Z');",
                )
                .unwrap();
        }

        let database = Database::open(temp_file.path()).unwrap();
        let connection = database.connection();

        assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
        let mut statement = connection
            .prepare(
                "SELECT id, title, completed, created_at, updated_at, completed_at
                 FROM tasks ORDER BY id",
            )
            .unwrap();
        let rows: Vec<(i64, String, bool, String, String, Option<String>)> = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();

        let owned = |text: &str| text.to_string();
        assert_eq!(
            rows,
            [
                // Pending: unchanged, completed_at stays NULL.
                (
                    1,
                    owned("Pending task"),
                    false,
                    owned("2026-11-01T08:00:00.000Z"),
                    owned("2026-11-01T08:00:00.000Z"),
                    None,
                ),
                // Completed: unchanged, completed_at backfilled from updated_at.
                (
                    2,
                    owned("Done task"),
                    true,
                    owned("2026-11-02T08:00:00.000Z"),
                    owned("2026-11-03T09:30:00.000Z"),
                    Some(owned("2026-11-03T09:30:00.000Z")),
                ),
                (
                    7,
                    owned("Late ID"),
                    true,
                    owned("2026-11-04T08:00:00.000Z"),
                    owned("2026-11-05T10:00:00.000Z"),
                    Some(owned("2026-11-05T10:00:00.000Z")),
                ),
            ]
        );
    }

    #[test]
    fn migration_005_adds_empty_due_dates_and_keeps_tasks() {
        let temp_file = TempDatabaseFile::new("migration-005");
        let rows_before = {
            let connection = Connection::open(temp_file.path()).unwrap();
            for (_, sql) in &MIGRATIONS[..4] {
                connection.execute_batch(sql).unwrap();
            }
            connection.pragma_update(None, "user_version", 4).unwrap();
            connection
                .execute_batch(
                    "INSERT INTO tasks (id, title, completed, completed_at) VALUES
                     (1, 'Pending', 0, NULL),
                     (4, 'Done',    1, '2026-11-03T09:30:00.000Z');",
                )
                .unwrap();
            task_rows(&connection)
        };

        let database = Database::open(temp_file.path()).unwrap();
        let connection = database.connection();

        assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
        assert_eq!(task_rows(connection), rows_before);
        let due_dates: i64 = connection
            .query_row("SELECT COUNT(due_date) FROM tasks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(due_dates, 0);
    }

    /// Every pre-005 column of every task, as text.
    fn task_rows(connection: &Connection) -> Vec<[Option<String>; 6]> {
        let mut statement = connection
            .prepare(
                "SELECT id, title, completed, completed_at, created_at, updated_at
                 FROM tasks ORDER BY id",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                let text = |i| {
                    row.get::<_, rusqlite::types::Value>(i).map(|v| match v {
                        rusqlite::types::Value::Null => None,
                        other => Some(format!("{other:?}")),
                    })
                };
                Ok([text(0)?, text(1)?, text(2)?, text(3)?, text(4)?, text(5)?])
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn reopening_a_migrated_database_does_not_rerun_migrations() {
        let temp_file = TempDatabaseFile::new("migration-rerun");
        drop(Database::open(temp_file.path()).unwrap());

        // Migration 004 is a plain ALTER TABLE: running it twice would fail
        // with "duplicate column", so a second open proves it was skipped.
        let database = Database::open(temp_file.path()).unwrap();

        assert_eq!(schema_version(database.connection()), LATEST_SCHEMA_VERSION);
    }

    /// Opens `path` the way `Database::open` does (busy timeout included)
    /// and returns how many migrations this connection applied.
    fn migrate(path: &Path) -> Result<u32> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        run_migrations(&mut connection)
    }

    /// How many `completed_at` columns `tasks` has (2 would mean 004 ran twice).
    fn completed_at_columns(connection: &Connection) -> i64 {
        connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('tasks') WHERE name = 'completed_at'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The original race, made deterministic: connection A reads the schema
    /// version, then (while A is paused at exactly that point) another
    /// process applies the pending migrations and commits. A must notice
    /// and apply nothing. The old code trusted its stale version and re-ran
    /// migration 004, failing with "duplicate column name: completed_at".
    #[test]
    fn a_migration_finished_by_another_process_after_our_version_read_is_not_rerun() {
        let temp_file = TempDatabaseFile::new("migration-race");
        let path = temp_file.path().to_path_buf();
        {
            let connection = Connection::open(&path).unwrap();
            for (_, sql) in &MIGRATIONS[..3] {
                connection.execute_batch(sql).unwrap();
            }
            connection.pragma_update(None, "user_version", 3).unwrap();
            connection
                .execute("INSERT INTO tasks (title, completed) VALUES ('Old', 1)", [])
                .unwrap();
        }

        let (read_tx, read_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let slow_opener = {
            let path = path.clone();
            std::thread::spawn(move || {
                test_hooks::set_after_version_read(move || {
                    read_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                });
                migrate(&path)
            })
        };

        // Wait until A holds a stale "version 3", then migrate under its feet.
        read_rx.recv().unwrap();
        let applied_by_other = migrate(&path).unwrap();
        go_tx.send(()).unwrap();
        let applied_by_slow = slow_opener
            .join()
            .unwrap()
            .expect("the paused opener must not fail or re-run migrations");

        assert_eq!(applied_by_other, LATEST_SCHEMA_VERSION - 3);
        assert_eq!(applied_by_slow, 0);
        let database = Database::open(&path).unwrap();
        let connection = database.connection();
        assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
        assert_eq!(completed_at_columns(connection), 1);
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let (title, completed_at): (String, Option<String>) = connection
            .query_row("SELECT title, completed_at FROM tasks", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(title, "Old");
        assert!(completed_at.is_some(), "the 004 backfill ran exactly once");
    }

    /// Many connections released at the same instant on a brand-new file:
    /// together they apply every migration exactly once, none fails, and
    /// all of them can then use the database. Repeated on fresh files to
    /// cover different interleavings.
    #[test]
    fn concurrent_first_opens_apply_each_migration_exactly_once() {
        const OPENERS: usize = 8;

        for round in 0..10 {
            let temp_file = TempDatabaseFile::new(&format!("concurrent-open-{round}"));
            let path = temp_file.path().to_path_buf();
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(OPENERS));

            let openers: Vec<_> = (0..OPENERS)
                .map(|index| {
                    let (path, barrier) = (path.clone(), barrier.clone());
                    std::thread::spawn(move || -> Result<u32> {
                        let mut connection = Connection::open(&path)?;
                        connection.busy_timeout(Duration::from_secs(5))?;
                        barrier.wait();
                        let applied = run_migrations(&mut connection)?;
                        // The opener can use the database straight away.
                        connection.execute(
                            "INSERT INTO tasks (title) VALUES (?1)",
                            [format!("from opener {index}")],
                        )?;
                        Ok(applied)
                    })
                })
                .collect();
            let applied: u32 = openers
                .into_iter()
                .map(|opener| {
                    opener
                        .join()
                        .unwrap()
                        .expect("every concurrent opener should succeed")
                })
                .sum();

            assert_eq!(applied, LATEST_SCHEMA_VERSION, "round {round}");
            let database = Database::open(&path).unwrap();
            let connection = database.connection();
            assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
            assert_eq!(completed_at_columns(connection), 1);
            let tasks: i64 = connection
                .query_row("SELECT COUNT(*) FROM tasks", [], |row| row.get(0))
                .unwrap();
            assert_eq!(tasks, OPENERS as i64);
        }
    }

    #[test]
    fn a_non_lifeos_sqlite_database_is_left_unchanged() {
        let temp_file = TempDatabaseFile::new("foreign-database");
        {
            let connection = Connection::open(temp_file.path()).unwrap();
            connection
                .execute_batch("CREATE TABLE photos (id INTEGER PRIMARY KEY, name TEXT);")
                .unwrap();
        }

        let message = open_error_message(temp_file.path());

        assert!(message.contains("not a LifeOS database"));
        let connection = Connection::open(temp_file.path()).unwrap();
        let tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(tables, ["photos"]);
        assert_eq!(schema_version(&connection), 0);
    }

    /// Opens `path` expecting a "not a LifeOS database" refusal, and checks
    /// the file is byte-for-byte unchanged with no journal left behind.
    fn assert_refused_and_untouched(path: &Path) {
        let before = fs::read(path).unwrap();

        let message = open_error_message(path);

        assert!(message.contains("not a LifeOS database"), "{message}");
        assert!(message.contains("left it unchanged"), "{message}");
        assert_eq!(fs::read(path).unwrap(), before, "the file must not change");
        let mut journal = path.as_os_str().to_owned();
        journal.push("-journal");
        assert!(
            !Path::new(&journal).exists(),
            "no journal may be left behind"
        );
    }

    #[test]
    fn a_foreign_database_with_any_pending_version_is_left_unchanged() {
        // Another program's file that happens to use user_version 1..=4, so
        // LifeOS would see "migrations pending" and, before this check,
        // applied some of them before failing.
        for version in 1..LATEST_SCHEMA_VERSION {
            let temp_file = TempDatabaseFile::new(&format!("foreign-v{version}"));
            {
                let connection = Connection::open(temp_file.path()).unwrap();
                connection
                    .execute_batch(
                        "CREATE TABLE photos (id INTEGER PRIMARY KEY, name TEXT);
                         INSERT INTO photos (name) VALUES ('beach.jpg');",
                    )
                    .unwrap();
                connection
                    .pragma_update(None, "user_version", version)
                    .unwrap();
            }

            assert_refused_and_untouched(temp_file.path());
            let connection = Connection::open(temp_file.path()).unwrap();
            assert_eq!(schema_version(&connection), version);
            let tables: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name != 'photos'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(tables, 0, "no LifeOS table may be created (v{version})");
        }
    }

    #[test]
    fn a_database_missing_tables_its_version_requires_is_left_unchanged() {
        // Looks like LifeOS (tasks and notes) but claims version 3 without
        // the habit tables: user_version alone is not trusted.
        let temp_file = TempDatabaseFile::new("incomplete-v3");
        {
            let connection = Connection::open(temp_file.path()).unwrap();
            for (_, sql) in &MIGRATIONS[..2] {
                connection.execute_batch(sql).unwrap();
            }
            connection.pragma_update(None, "user_version", 3).unwrap();
        }
        assert_refused_and_untouched(temp_file.path());
        assert!(open_error_message(temp_file.path()).contains("has no `habits` table"));

        // A `tasks` table that isn't LifeOS's (wrong columns), at version 0.
        let other_tasks = TempDatabaseFile::new("foreign-tasks-table");
        Connection::open(other_tasks.path())
            .unwrap()
            .execute_batch("CREATE TABLE tasks (id INTEGER PRIMARY KEY, label TEXT);")
            .unwrap();
        assert_refused_and_untouched(other_tasks.path());
        assert!(
            open_error_message(other_tasks.path())
                .contains("its `tasks` table has no `title` column")
        );
    }

    #[test]
    fn genuine_older_lifeos_databases_of_every_version_still_upgrade() {
        for version in 0..LATEST_SCHEMA_VERSION {
            let temp_file = TempDatabaseFile::new(&format!("genuine-v{version}"));
            {
                let connection = Connection::open(temp_file.path()).unwrap();
                // Version 0 is a pre-tracking database made by 001 and 002.
                let applied = if version == 0 { 2 } else { version as usize };
                for (_, sql) in &MIGRATIONS[..applied] {
                    connection.execute_batch(sql).unwrap();
                }
                connection
                    .pragma_update(None, "user_version", version)
                    .unwrap();
                connection
                    .execute("INSERT INTO tasks (title) VALUES ('Keep me')", [])
                    .unwrap();
            }

            let database = Database::open(temp_file.path())
                .unwrap_or_else(|error| panic!("v{version} should upgrade: {error:#}"));

            let connection = database.connection();
            assert_eq!(schema_version(connection), LATEST_SCHEMA_VERSION);
            let title: String = connection
                .query_row("SELECT title FROM tasks", [], |row| row.get(0))
                .unwrap();
            assert_eq!(title, "Keep me", "v{version}");
        }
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
