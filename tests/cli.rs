//! End-to-end tests: every test runs the real `lifeos` executable as a
//! separate process, against its own temporary database.
//!
//! Isolation and safety:
//! - Each test gets a private temp folder, deleted afterwards.
//! - Every child process gets `LIFEOS_DB` *and* `LOCALAPPDATA` pointing into
//!   that folder, so even a bug in path handling could not reach the real
//!   LifeOS database.
//! - Environment variables are only set on the child (`Command::env`),
//!   never on the test process, so parallel tests cannot affect each other.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::Local;
use rusqlite::{Connection, OpenFlags};

/// Path to the compiled binary, provided by Cargo for integration tests.
const LIFEOS: &str = env!("CARGO_BIN_EXE_lifeos");

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

/// A private temp folder for one test. Deleted when dropped.
struct TestEnv {
    root: PathBuf,
}

impl TestEnv {
    /// `name` must be unique per test, because tests run in parallel.
    /// The folder name contains a space to exercise path handling.
    fn new(name: &str) -> Self {
        let folder = format!("lifeos-cli-test-{}-{name} dir", std::process::id());
        let root = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&root); // leftovers from a crashed run
        fs::create_dir_all(&root).expect("creating the test folder should succeed");
        Self { root }
    }

    /// The database this test's `LIFEOS_DB` points to.
    fn database_path(&self) -> PathBuf {
        self.root.join("data dir").join("lifeos.db")
    }

    /// Stand-in for `%LOCALAPPDATA%`, so the default location is also isolated.
    fn local_app_data(&self) -> PathBuf {
        self.root.join("local app data")
    }

    /// A command for the real executable, isolated to this test's folder.
    /// Tests may adjust it further (e.g. `env_remove`) before running it.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(LIFEOS);
        command
            .args(args)
            .env("LIFEOS_DB", self.database_path())
            .env("LOCALAPPDATA", self.local_app_data())
            .current_dir(&self.root);
        command
    }

    /// Runs `lifeos <args>` with no input (stdin is closed immediately).
    fn run(&self, args: &[&str]) -> Run {
        run(self.command(args), "")
    }

    /// Runs `lifeos <args>`, typing `input` into its stdin.
    fn run_with_input(&self, args: &[&str], input: &str) -> Run {
        run(self.command(args), input)
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The captured result of one process run.
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    /// Asserts the command succeeded (exit code 0) and returns its stdout.
    fn success(self) -> String {
        self.expect_code(0);
        self.stdout
    }

    /// Asserts a LifeOS error (exit code 1) and returns its stderr.
    fn failure(self) -> String {
        self.expect_code(1);
        self.stderr
    }

    /// Asserts a command-line usage error from clap (exit code 2) and returns stderr.
    fn usage_error(self) -> String {
        self.expect_code(2);
        self.stderr
    }

    fn expect_code(&self, expected: i32) {
        assert_eq!(
            self.code,
            Some(expected),
            "unexpected exit code\n--- stdout ---\n{}\n--- stderr ---\n{}",
            self.stdout,
            self.stderr
        );
    }
}

fn run(mut command: Command, input: &str) -> Run {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the lifeos executable should start");

    // Write the input, then drop stdin so the child sees end-of-input.
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin
        .write_all(input.as_bytes())
        .expect("writing to stdin should succeed");
    drop(stdin);

    let output = child
        .wait_with_output()
        .expect("waiting for lifeos should succeed");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Collapses all runs of whitespace to single spaces, so assertions don't
/// depend on column alignment.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// Opens a database read-only with plain SQLite (not through LifeOS).
fn open_read_only(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database should open read-only")
}

/// Counts rows in `table` (a fixed table name from the test, not user input).
fn count_rows(database: &Path, table: &str) -> i64 {
    open_read_only(database)
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("counting rows should succeed")
}

/// Extracts the path from a "Backup created: <path>" line.
fn backup_path_from(stdout: &str) -> PathBuf {
    let line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Backup created: "))
        .expect("output should name the backup file");
    PathBuf::from(line.trim())
}

// ---------------------------------------------------------------------------
// Help, version and argument parsing
// ---------------------------------------------------------------------------

#[test]
fn help_lists_every_command_without_touching_a_database() {
    let env = TestEnv::new("help");

    let stdout = env.run(&["--help"]).success();

    for command in ["today", "task", "note", "habit", "stats", "backup"] {
        assert!(stdout.contains(command), "help should list `{command}`");
    }
    assert!(!env.database_path().exists());
}

#[test]
fn help_and_version_work_even_without_any_database_location() {
    let env = TestEnv::new("help-no-location");
    let mut help = env.command(&["--help"]);
    help.env_remove("LIFEOS_DB").env_remove("LOCALAPPDATA");
    let mut version = env.command(&["--version"]);
    version.env_remove("LIFEOS_DB").env_remove("LOCALAPPDATA");

    run(help, "").success();
    let version_output = run(version, "").success();

    assert!(version_output.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn no_arguments_prints_help_and_succeeds() {
    let env = TestEnv::new("no-args");

    let stdout = env.run(&[]).success();

    assert!(stdout.contains("Usage:"));
    assert!(!env.database_path().exists());
}

#[test]
fn subcommand_help_lists_its_actions() {
    let env = TestEnv::new("subcommand-help");

    let task_help = env.run(&["task", "--help"]).success();
    let habit_help = env.run(&["habit", "--help"]).success();

    for action in ["add", "list", "show", "done", "delete"] {
        assert!(task_help.contains(action));
    }
    for action in ["add", "list", "show", "check", "history", "archive"] {
        assert!(habit_help.contains(action));
    }
}

#[test]
fn unknown_commands_and_bad_arguments_are_usage_errors() {
    let env = TestEnv::new("usage-errors");

    assert!(
        env.run(&["bogus"])
            .usage_error()
            .contains("unrecognized subcommand")
    );
    assert!(
        env.run(&["task", "show", "abc"])
            .usage_error()
            .contains("invalid value")
    );
    assert!(
        env.run(&["task", "show", "0"])
            .usage_error()
            .contains("invalid value")
    );
    assert!(env.run(&["task", "add"]).usage_error().contains("required"));
    assert!(!env.database_path().exists());
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

#[test]
fn task_lifecycle_persists_across_separate_processes() {
    let env = TestEnv::new("task-lifecycle");

    assert!(
        env.run(&["task", "list"])
            .success()
            .contains("No tasks yet")
    );
    assert!(
        env.run(&["task", "add", "Study Rust"])
            .success()
            .contains("Added task 1: Study Rust")
    );
    assert!(
        env.run(&["task", "add", "Build LifeOS"])
            .success()
            .contains("Added task 2: Build LifeOS")
    );

    // Each command below is a new process reading the same database file.
    let list = squash(&env.run(&["task", "list"]).success());
    assert!(list.contains("1 [ ] Study Rust"));
    assert!(list.contains("2 [ ] Build LifeOS"));

    let show = squash(&env.run(&["task", "show", "1"]).success());
    assert!(show.contains("Title: Study Rust"));
    assert!(show.contains("Status: pending"));

    assert!(
        env.run(&["task", "done", "1"])
            .success()
            .contains("Completed task 1")
    );
    assert!(squash(&env.run(&["task", "list"]).success()).contains("1 [x] Study Rust"));
    assert!(squash(&env.run(&["task", "show", "1"]).success()).contains("Status: done"));

    assert!(
        env.run(&["task", "delete", "2"])
            .success()
            .contains("Deleted task 2")
    );
    let list = env.run(&["task", "list"]).success();
    assert!(list.contains("Study Rust"));
    assert!(!list.contains("Build LifeOS"));
    assert_eq!(count_rows(&env.database_path(), "tasks"), 1);
}

#[test]
fn completing_a_task_twice_succeeds() {
    let env = TestEnv::new("task-done-twice");
    env.run(&["task", "add", "Once"]).success();

    env.run(&["task", "done", "1"]).success();
    env.run(&["task", "done", "1"]).success();

    assert!(squash(&env.run(&["task", "list"]).success()).contains("1 [x] Once"));
}

#[test]
fn task_errors_are_clear_and_exit_with_code_1() {
    let env = TestEnv::new("task-errors");

    for args in [
        ["task", "show", "99"],
        ["task", "done", "99"],
        ["task", "delete", "99"],
    ] {
        assert!(env.run(&args).failure().contains("task 99 does not exist"));
    }
    let empty_title = env.run(&["task", "add", "   "]).failure();
    assert!(empty_title.contains("Failed to add task"));
    assert!(empty_title.contains("task title cannot be empty"));
    assert_eq!(count_rows(&env.database_path(), "tasks"), 0);
}

// ---------------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------------

#[test]
fn note_lifecycle_persists_across_separate_processes() {
    let env = TestEnv::new("note-lifecycle");

    assert!(
        env.run(&["note", "list"])
            .success()
            .contains("No notes yet")
    );
    assert!(
        env.run(&["note", "add", "Buy milk and eggs", "--title", "Shopping"])
            .success()
            .contains("Added note 1: Shopping")
    );
    assert!(
        env.run(&["note", "add", "My first note"])
            .success()
            .contains("Added note 2: My first note")
    );

    let list = squash(&env.run(&["note", "list"]).success());
    assert!(list.contains("1 Shopping"));
    assert!(list.contains("2 My first note"));

    let show = env.run(&["note", "show", "1"]).success();
    assert!(squash(&show).contains("Title: Shopping"));
    assert!(show.contains("Buy milk and eggs"));

    // Editing content keeps the title...
    env.run(&["note", "edit", "2", "Updated note content"])
        .success();
    let show = env.run(&["note", "show", "2"]).success();
    assert!(squash(&show).contains("Title: My first note"));
    assert!(show.contains("Updated note content"));

    // ...unless a new title is given.
    env.run(&["note", "edit", "2", "Newer content", "-t", "Renamed"])
        .success();
    let show = env.run(&["note", "show", "2"]).success();
    assert!(squash(&show).contains("Title: Renamed"));
    assert!(show.contains("Newer content"));
}

#[test]
fn note_delete_only_happens_after_yes() {
    let env = TestEnv::new("note-delete-confirm");
    env.run(&["note", "add", "Keep or delete", "-t", "Target"])
        .success();

    // No input at all (end of input) cancels.
    let no_input = env.run(&["note", "delete", "1"]).success();
    assert!(no_input.contains("Delete note 1 \"Target\"? [y/N]"));
    assert!(no_input.contains("Cancelled"));

    // Anything other than y/yes cancels.
    for answer in ["n\n", "\n", "maybe\n"] {
        let output = env
            .run_with_input(&["note", "delete", "1"], answer)
            .success();
        assert!(
            output.contains("Cancelled"),
            "answer {answer:?} should cancel"
        );
    }
    assert_eq!(count_rows(&env.database_path(), "notes"), 1);

    // "yes" (any letter case) deletes.
    let output = env
        .run_with_input(&["note", "delete", "1"], "YES\n")
        .success();
    assert!(output.contains("Deleted note 1"));
    assert_eq!(count_rows(&env.database_path(), "notes"), 0);
}

#[test]
fn deleting_a_missing_note_fails_without_asking() {
    let env = TestEnv::new("note-delete-missing");

    let run = env.run_with_input(&["note", "delete", "5"], "y\n");

    assert!(!run.stdout.contains("[y/N]"));
    assert!(run.failure().contains("note 5 does not exist"));
}

#[test]
fn note_validation_errors_are_clear() {
    let env = TestEnv::new("note-errors");

    assert!(
        env.run(&["note", "add", "  "])
            .failure()
            .contains("note content cannot be empty")
    );
    assert!(
        env.run(&["note", "add", "Body", "--title", " "])
            .failure()
            .contains("note title cannot be empty")
    );
    assert!(
        env.run(&["note", "edit", "9", "Body"])
            .failure()
            .contains("note 9 does not exist")
    );
    assert!(
        env.run(&["note", "show", "9"])
            .failure()
            .contains("note 9 does not exist")
    );
    assert_eq!(count_rows(&env.database_path(), "notes"), 0);
}

// ---------------------------------------------------------------------------
// Habits
// ---------------------------------------------------------------------------

#[test]
fn habit_lifecycle_persists_across_separate_processes() {
    let env = TestEnv::new("habit-lifecycle");

    assert!(
        env.run(&["habit", "list"])
            .success()
            .contains("No active habits")
    );
    assert!(
        env.run(&["habit", "add", "Reading", "-d", "20 pages a day"])
            .success()
            .contains("Added habit 1: Reading")
    );
    env.run(&["habit", "add", "Exercise"]).success();
    assert!(squash(&env.run(&["habit", "list"]).success()).contains("1 Reading (20 pages a day)"));

    let check = env.run(&["habit", "check", "1"]).success();
    assert!(check.contains(&format!("Checked in \"Reading\" for {}", today())));
    assert!(check.contains("Current streak: 1 day"));

    let show = squash(&env.run(&["habit", "show", "1"]).success());
    assert!(show.contains("Name: Reading"));
    assert!(show.contains("Description: 20 pages a day"));
    assert!(show.contains("Done today: yes"));
    assert!(show.contains("Current streak: 1 day"));
    assert!(show.contains("Total days: 1"));

    assert!(
        env.run(&["habit", "history", "1"])
            .success()
            .contains(&today())
    );
    assert!(
        env.run(&["habit", "history", "2"])
            .success()
            .contains("no check-ins yet")
    );

    assert!(
        env.run(&["habit", "archive", "2"])
            .success()
            .contains("Archived habit 2: Exercise")
    );
    let list = env.run(&["habit", "list"]).success();
    assert!(list.contains("Reading"));
    assert!(!list.contains("Exercise"));
    assert!(squash(&env.run(&["habit", "show", "2"]).success()).contains("Status: archived"));
    assert!(
        env.run(&["habit", "check", "2"])
            .failure()
            .contains("habit 2 is archived")
    );
}

#[test]
fn duplicate_check_in_is_reported_and_not_stored_twice() {
    let env = TestEnv::new("habit-duplicate");
    env.run(&["habit", "add", "Reading"]).success();

    env.run(&["habit", "check", "1"]).success();
    let second = env.run(&["habit", "check", "1"]).success();

    assert!(second.contains("already checked in"));
    assert_eq!(count_rows(&env.database_path(), "habit_checkins"), 1);
}

#[test]
fn invalid_habit_ids_give_clear_errors() {
    let env = TestEnv::new("habit-errors");

    for action in ["show", "check", "history", "archive"] {
        assert!(
            env.run(&["habit", action, "42"])
                .failure()
                .contains("habit 42 does not exist"),
            "`habit {action} 42` should report a missing habit"
        );
    }
    env.run(&["habit", "check", "0"]).usage_error();
    assert!(
        env.run(&["habit", "add", " "])
            .failure()
            .contains("habit name cannot be empty")
    );
}

// ---------------------------------------------------------------------------
// Dashboard and statistics
// ---------------------------------------------------------------------------

#[test]
fn dashboard_and_reports_handle_an_empty_database() {
    let env = TestEnv::new("reports-empty");

    let today_output = squash(&env.run(&["today"]).success());
    assert!(today_output.contains(&format!("Date: {}", today())));
    assert!(today_output.contains("Total: 0"));
    assert!(today_output.contains("No active habits."));
    assert!(today_output.contains("Tasks completed: 0/0 (no data)"));
    assert!(today_output.contains("Nothing tracked yet"));

    assert!(squash(&env.run(&["stats"]).success()).contains("Completion: 0/0 (no data)"));
    assert!(squash(&env.run(&["stats", "tasks"]).success()).contains("Total created: 0"));
    assert!(
        env.run(&["stats", "habits"])
            .success()
            .contains("No active habits")
    );
    for period in ["weekly", "monthly"] {
        let report = squash(&env.run(&["stats", period]).success());
        assert!(report.contains("No active habits."));
        assert!(report.contains("All habits 0/0 (no data)"));
    }
}

#[test]
fn dashboard_and_reports_show_current_values() {
    let env = TestEnv::new("reports-values");
    for title in ["A", "B", "C"] {
        env.run(&["task", "add", title]).success();
    }
    env.run(&["task", "done", "2"]).success();
    env.run(&["habit", "add", "Reading"]).success();
    env.run(&["habit", "add", "Exercise"]).success();
    env.run(&["habit", "check", "1"]).success();

    let dashboard = squash(&env.run(&["today"]).success());
    assert!(dashboard.contains("Total: 3 Completed: 1 Pending: 2"));
    assert!(dashboard.contains("Reading [Completed]"));
    assert!(dashboard.contains("Exercise [Pending]"));
    assert!(dashboard.contains("Tasks completed: 1/3 (33%)"));
    assert!(dashboard.contains("Habits completed: 1/2 (50%)"));

    let overview = squash(&env.run(&["stats"]).success());
    assert!(overview.contains("Completion: 1/3 (33%)"));
    assert!(overview.contains("Active habits: 2"));
    assert!(overview.contains("Check-ins: 1"));
    assert!(overview.contains("Completion: 1/2 (50%)"));

    let tasks = squash(&env.run(&["stats", "tasks"]).success());
    assert!(tasks.contains("Created this week: 3 (1 completed)"));
    assert!(tasks.contains("Created this month: 3 (1 completed)"));

    // Columns: ID, name, current streak, longest streak, days, completion.
    let habits = squash(&env.run(&["stats", "habits"]).success());
    assert!(habits.contains("1 Reading 1 1 1 1/1 (100%)"));
    assert!(habits.contains("2 Exercise 0 0 0 0/1 (0%)"));
    assert!(habits.contains("All habits: 1/2 (50%)"));

    for (period, title) in [("weekly", "WEEKLY REPORT"), ("monthly", "MONTHLY REPORT")] {
        let report = squash(&env.run(&["stats", period]).success());
        assert!(report.contains(title));
        assert!(report.contains("Tasks created: 3 (1 completed)"));
        assert!(report.contains("Reading 1/1 (100%)"));
        assert!(report.contains("All habits 1/2 (50%)"));
    }
}

// ---------------------------------------------------------------------------
// Backup
// ---------------------------------------------------------------------------

#[test]
fn default_backup_is_a_valid_copy_in_the_backups_folder() {
    let env = TestEnv::new("backup-default");
    env.run(&["task", "add", "Back me up"]).success();
    env.run(&["habit", "add", "Reading"]).success();
    env.run(&["habit", "check", "1"]).success();

    let stdout = env.run(&["backup"]).success();

    let backup = backup_path_from(&stdout);
    let backups_folder = env.database_path().with_file_name("backups");
    assert_eq!(
        fs::canonicalize(backup.parent().unwrap()).unwrap(),
        fs::canonicalize(&backups_folder).unwrap()
    );
    let file_name = backup.file_name().unwrap().to_string_lossy().into_owned();
    assert!(file_name.starts_with("lifeos-backup-") && file_name.ends_with(".db"));

    let connection = open_read_only(&backup);
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(count_rows(&backup, "tasks"), 1);
    assert_eq!(count_rows(&backup, "habit_checkins"), 1);
}

#[test]
fn custom_backup_destination_is_created_and_never_overwritten() {
    let env = TestEnv::new("backup-custom");
    env.run(&["note", "add", "Precious"]).success();
    let destination = env
        .root
        .join("My Backups")
        .join("nested")
        .join("my backup.db");
    let destination_arg = destination.to_str().unwrap();

    let stdout = env.run(&["backup", destination_arg]).success();
    assert_eq!(backup_path_from(&stdout), destination);
    assert_eq!(count_rows(&destination, "notes"), 1);

    let original_bytes = fs::read(&destination).unwrap();
    env.run(&["note", "add", "Newer"]).success();
    let error = env.run(&["backup", destination_arg]).failure();

    assert!(error.contains("already exists"));
    assert!(error.contains(destination_arg));
    assert_eq!(fs::read(&destination).unwrap(), original_bytes);
}

#[test]
fn backup_onto_the_live_database_is_refused() {
    let env = TestEnv::new("backup-same-file");
    env.run(&["task", "add", "Keep me"]).success();
    let database = env.database_path();

    let error = env.run(&["backup", database.to_str().unwrap()]).failure();

    assert!(error.contains("is the LifeOS database itself"));
    assert!(env.run(&["task", "list"]).success().contains("Keep me"));
}

#[test]
fn database_stays_usable_after_backup_and_backup_stays_frozen() {
    let env = TestEnv::new("backup-source-usable");
    env.run(&["task", "add", "Before backup"]).success();
    let backup = backup_path_from(&env.run(&["backup"]).success());

    env.run(&["task", "add", "After backup"]).success();

    let list = env.run(&["task", "list"]).success();
    assert!(list.contains("Before backup") && list.contains("After backup"));
    assert_eq!(count_rows(&backup, "tasks"), 1);
}

// ---------------------------------------------------------------------------
// Database selection and isolation
// ---------------------------------------------------------------------------

#[test]
fn separate_test_databases_do_not_share_data() {
    let first = TestEnv::new("isolation-first");
    let second = TestEnv::new("isolation-second");

    first.run(&["task", "add", "Only in the first"]).success();

    assert!(
        second
            .run(&["task", "list"])
            .success()
            .contains("No tasks yet")
    );
    assert_ne!(first.database_path(), second.database_path());
}

#[test]
fn lifeos_db_selects_the_database_file() {
    let env = TestEnv::new("select-lifeos-db");
    let custom = env.root.join("custom place").join("other.db");
    let mut command = env.command(&["task", "add", "Custom location"]);
    command.env("LIFEOS_DB", &custom);

    run(command, "").success();

    assert_eq!(count_rows(&custom, "tasks"), 1);
    assert!(!env.database_path().exists());
    assert!(!env.local_app_data().exists());
}

#[test]
fn without_lifeos_db_the_default_location_is_used() {
    let env = TestEnv::new("default-location");
    let default_database = env.local_app_data().join("LifeOS").join("lifeos.db");

    let mut unset = env.command(&["task", "add", "Default location"]);
    unset.env_remove("LIFEOS_DB");
    run(unset, "").success();

    // An empty LIFEOS_DB counts as not set.
    let mut empty = env.command(&["task", "add", "Also default"]);
    empty.env("LIFEOS_DB", "");
    run(empty, "").success();

    assert_eq!(count_rows(&default_database, "tasks"), 2);
    assert!(!env.database_path().exists());
}

#[test]
fn no_database_location_is_an_error_and_creates_nothing() {
    let env = TestEnv::new("no-location");
    let empty_folder = env.root.join("working folder");
    fs::create_dir_all(&empty_folder).unwrap();
    let mut command = env.command(&["task", "list"]);
    command
        .env_remove("LIFEOS_DB")
        .env_remove("LOCALAPPDATA")
        .current_dir(&empty_folder);

    let error = run(command, "").failure();

    assert!(error.contains("neither LIFEOS_DB nor LOCALAPPDATA is set"));
    assert_eq!(fs::read_dir(&empty_folder).unwrap().count(), 0);
}

#[test]
fn unusable_database_paths_give_errors_naming_the_path() {
    let env = TestEnv::new("bad-paths");

    // A plain file where the database folder should be.
    let blocker = env.root.join("not a folder");
    fs::write(&blocker, "just a file").unwrap();
    let mut command = env.command(&["task", "list"]);
    command.env("LIFEOS_DB", blocker.join("lifeos.db"));
    let error = run(command, "").failure();
    assert!(error.contains("Failed to create database directory"));
    assert!(error.contains(blocker.to_str().unwrap()));

    // A file that is not an SQLite database.
    let corrupt = env.root.join("corrupt.db");
    fs::write(&corrupt, "this is not a database").unwrap();
    let mut command = env.command(&["today"]);
    command.env("LIFEOS_DB", &corrupt);
    let error = run(command, "").failure();
    assert!(error.contains("Failed to initialize database"));
    assert!(error.contains(corrupt.to_str().unwrap()));
    assert!(error.contains("not a database"));
    assert_eq!(fs::read(&corrupt).unwrap(), b"this is not a database");
}
