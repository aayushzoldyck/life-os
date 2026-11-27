//! End-to-end tests: every test runs the real `life` executable as a
//! separate process, against its own temporary database.
//!
//! Isolation and safety:
//! - Each test gets a private temp folder, deleted afterwards.
//! - Every child process gets `LIFEOS_DB` *and* the platform data-folder
//!   variables (`LOCALAPPDATA`, `HOME`, `XDG_DATA_HOME`) pointing into that
//!   folder, so even a bug in path handling could not reach the real LifeOS
//!   database or config file.
//! - Environment variables are only set on the child (`Command::env`),
//!   never on the test process, so parallel tests cannot affect each other.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::{Days, Local, NaiveDate};
use rusqlite::{Connection, OpenFlags};

/// Path to the compiled binary, provided by Cargo for integration tests.
const LIFE: &str = env!("CARGO_BIN_EXE_life");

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

    /// Stand-in for `%LOCALAPPDATA%` (and `HOME` / `XDG_DATA_HOME` on other
    /// platforms), so the default location is also isolated.
    fn local_app_data(&self) -> PathBuf {
        self.root.join("local app data")
    }

    /// The LifeOS data folder the child process uses by default (where the
    /// default database and the config file live).
    fn data_folder(&self) -> PathBuf {
        let base = self.local_app_data();
        if cfg!(windows) {
            base.join("LifeOS")
        } else if cfg!(target_os = "macos") {
            base.join("Library/Application Support/LifeOS")
        } else {
            base.join("lifeos")
        }
    }

    /// Writes the config file the child process will read.
    fn write_config(&self, text: &str) {
        fs::create_dir_all(self.data_folder()).unwrap();
        fs::write(self.data_folder().join("config.txt"), text).unwrap();
    }

    /// A command for the real executable, isolated to this test's folder.
    /// Tests may adjust it further (e.g. `env_remove`) before running it.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(LIFE);
        command
            .args(args)
            .env("LIFEOS_DB", self.database_path())
            .env("LOCALAPPDATA", self.local_app_data())
            .env("HOME", self.local_app_data())
            .env("XDG_DATA_HOME", self.local_app_data())
            .current_dir(&self.root);
        command
    }

    /// Runs `life <args>` with no input (stdin is closed immediately).
    fn run(&self, args: &[&str]) -> Run {
        run(self.command(args), "")
    }

    /// Runs `life <args>`, typing `input` into its stdin.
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
        .expect("the life executable should start");

    // Write the input, then drop stdin so the child sees end-of-input.
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin
        .write_all(input.as_bytes())
        .expect("writing to stdin should succeed");
    drop(stdin);

    let output = child
        .wait_with_output()
        .expect("waiting for life should succeed");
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

/// The raw `completed_at` value stored for task `id` (read directly from SQLite).
fn stored_completed_at(env: &TestEnv, id: i64) -> Option<String> {
    open_read_only(&env.database_path())
        .query_row(
            "SELECT completed_at FROM tasks WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .expect("the task should exist")
}

/// Rewrites a task's stored timestamps (raw UTC text) in the test's own
/// database, to simulate tasks created or completed on earlier days, which
/// the CLI itself cannot do. `completed_at = None` makes the task pending.
/// Records a check-in for an earlier day directly in the test's own
/// database, because the CLI only ever checks in for today.
fn insert_check_in(env: &TestEnv, habit_id: i64, date: NaiveDate) {
    Connection::open(env.database_path())
        .expect("test database should open")
        .execute(
            "INSERT INTO habit_checkins (habit_id, completed_on) VALUES (?1, ?2)",
            rusqlite::params![habit_id, date.format("%Y-%m-%d").to_string()],
        )
        .expect("inserting a test check-in should succeed");
}

fn days_ago(days: u64) -> NaiveDate {
    Local::now().date_naive() - Days::new(days)
}

/// The check-in dates of a habit, oldest first, read directly from SQLite.
fn stored_check_ins(env: &TestEnv, habit_id: i64) -> Vec<String> {
    let connection = open_read_only(&env.database_path());
    let mut statement = connection
        .prepare(
            "SELECT completed_on FROM habit_checkins
             WHERE habit_id = ?1 ORDER BY completed_on",
        )
        .unwrap();
    statement
        .query_map([habit_id], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn set_stored_task_times(env: &TestEnv, id: i64, created_at: &str, completed_at: Option<&str>) {
    Connection::open(env.database_path())
        .expect("test database should open")
        .execute(
            "UPDATE tasks
             SET created_at = ?2,
                 updated_at = COALESCE(?3, ?2),
                 completed_at = ?3,
                 completed = (?3 IS NOT NULL)
             WHERE id = ?1",
            rusqlite::params![id, created_at, completed_at],
        )
        .expect("updating test task times should succeed");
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

    for command in [
        "today", "task", "note", "habit", "stats", "backup", "restore", "config",
    ] {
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

    for action in ["add", "list", "show", "edit", "done", "undo", "delete"] {
        assert!(task_help.contains(action));
    }
    for action in [
        "add",
        "list",
        "show",
        "check",
        "undo",
        "history",
        "archive",
        "unarchive",
    ] {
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
        env.run_with_input(&["task", "delete", "2"], "y\n")
            .success()
            .contains("Deleted task 2")
    );
    let list = env.run(&["task", "list"]).success();
    assert!(list.contains("Study Rust"));
    assert!(!list.contains("Build LifeOS"));
    assert_eq!(count_rows(&env.database_path(), "tasks"), 1);
}

#[test]
fn task_edit_changes_title_and_keeps_status_across_processes() {
    let env = TestEnv::new("task-edit");
    env.run(&["task", "add", "Study Rust"]).success();
    env.run(&["task", "done", "1"]).success();
    let completed_before = stored_completed_at(&env, 1);
    assert!(completed_before.is_some());

    let output = env
        .run(&["task", "edit", "1", "Study advanced Rust"])
        .success();

    assert!(output.contains("Updated task 1: Study advanced Rust"));
    let show = squash(&env.run(&["task", "show", "1"]).success());
    assert!(show.contains("Title: Study advanced Rust"));
    assert!(show.contains("Status: done"));
    // Editing must not move the stored completion time (exact, to the millisecond).
    assert_eq!(stored_completed_at(&env, 1), completed_before);
}

#[test]
fn task_edit_rejects_bad_input() {
    let env = TestEnv::new("task-edit-errors");
    env.run(&["task", "add", "Keep me"]).success();

    assert!(
        env.run(&["task", "edit", "1", "   "])
            .failure()
            .contains("task title cannot be empty")
    );
    assert!(
        env.run(&["task", "edit", "99", "New"])
            .failure()
            .contains("task 99 does not exist")
    );
    env.run(&["task", "edit", "0", "New"]).usage_error();
    env.run(&["task", "edit", "1"]).usage_error();
    assert!(env.run(&["task", "list"]).success().contains("Keep me"));
}

#[test]
fn task_due_dates_filters_and_dashboard() {
    let env = TestEnv::new("task-due");
    let yesterday = days_ago(1).format("%Y-%m-%d").to_string();

    assert!(
        env.run(&["task", "add", "Pay rent", "--due", "2099-12-01"])
            .success()
            .contains("Added task 1: Pay rent  (due 2099-12-01)")
    );
    env.run(&["task", "add", "Call bank", "--due-date", "today"])
        .success();
    env.run(&["task", "add", "Late report", "--due", &yesterday])
        .success();
    env.run(&["task", "add", "Done late", "--due", &yesterday])
        .success();
    env.run(&["task", "done", "4"]).success();
    env.run(&["task", "add", "Someday"]).success();

    let list = squash(&env.run(&["task", "list"]).success());
    assert!(list.contains("1 [ ] Pay rent (due 2099-12-01)"));
    assert!(list.contains("2 [ ] Call bank (due today)"));
    assert!(list.contains(&format!("3 [ ] Late report (overdue, due {yesterday})")));
    // Completed tasks are never overdue.
    assert!(list.contains(&format!("4 [x] Done late (due {yesterday})")));
    assert!(list.contains("5 [ ] Someday"));

    let overdue = env.run(&["task", "list", "--overdue"]).success();
    assert!(overdue.contains("Late report"));
    assert_eq!(overdue.lines().count(), 1);

    let due_today = env.run(&["task", "list", "--due-today"]).success();
    assert!(due_today.contains("Call bank"));
    assert_eq!(due_today.lines().count(), 1);

    let completed = env
        .run(&["task", "list", "--status", "completed"])
        .success();
    assert_eq!(completed.lines().count(), 1);
    assert_eq!(
        env.run(&["task", "list", "--status", "pending"])
            .success()
            .lines()
            .count(),
        4
    );

    let by_due: Vec<String> = env
        .run(&["task", "list", "--sort", "due"])
        .success()
        .lines()
        .map(|line| squash(line).split(' ').next().unwrap_or("").to_string())
        .collect();
    assert_eq!(by_due, ["3", "4", "2", "1", "5"]);

    // Edit only the due date, then remove it; the title stays.
    assert!(
        env.run(&["task", "edit", "1", "--due", "2099-12-24"])
            .success()
            .contains("Updated task 1: Pay rent  (due 2099-12-24)")
    );
    assert!(squash(&env.run(&["task", "show", "1"]).success()).contains("Due: 2099-12-24"));
    env.run(&["task", "edit", "1", "--no-due"]).success();
    assert!(!env.run(&["task", "show", "1"]).success().contains("Due:"));

    let dashboard = squash(&env.run(&["today"]).success());
    assert!(dashboard.contains("Due today: 1"));
    assert!(dashboard.contains("Overdue: 1"));
    assert!(dashboard.contains("1 task(s) overdue"));

    assert!(
        env.run(&["task", "add", "Bad", "--due", "2026-02-30"])
            .failure()
            .contains("invalid due date \"2026-02-30\"")
    );
    assert!(
        env.run(&["task", "edit", "1", "--due", "next week"])
            .failure()
            .contains("invalid due date")
    );
    env.run(&["task", "list", "--overdue", "--status", "completed"])
        .usage_error();
    assert_eq!(count_rows(&env.database_path(), "tasks"), 5);

    let empty = TestEnv::new("task-due-empty");
    assert!(
        empty
            .run(&["task", "list", "--overdue"])
            .success()
            .contains("No overdue tasks.")
    );
}

#[test]
fn task_undo_reopens_a_done_task_across_processes() {
    let env = TestEnv::new("task-undo");
    env.run(&["task", "add", "Study Rust"]).success();
    env.run(&["task", "done", "1"]).success();
    assert!(squash(&env.run(&["task", "show", "1"]).success()).contains("Completed:"));

    let output = env.run(&["task", "undo", "1"]).success();

    assert!(output.contains("Task 1 is pending: Study Rust"));
    assert!(squash(&env.run(&["task", "list"]).success()).contains("1 [ ] Study Rust"));
    let show = squash(&env.run(&["task", "show", "1"]).success());
    assert!(show.contains("Status: pending"));
    assert!(!show.contains("Completed:"));
    assert_eq!(stored_completed_at(&env, 1), None);

    // Undoing again is harmless; completing again works.
    env.run(&["task", "undo", "1"]).success();
    env.run(&["task", "done", "1"]).success();
    assert!(squash(&env.run(&["task", "list"]).success()).contains("1 [x] Study Rust"));
}

#[test]
fn task_undo_and_done_report_missing_or_invalid_ids() {
    let env = TestEnv::new("task-undo-errors");

    assert!(
        env.run(&["task", "undo", "99"])
            .failure()
            .contains("task 99 does not exist")
    );
    env.run(&["task", "undo", "0"]).usage_error();
    env.run(&["task", "undo", "abc"]).usage_error();
}

#[test]
fn task_delete_only_happens_after_yes() {
    let env = TestEnv::new("task-delete-confirm");
    env.run(&["task", "add", "Target"]).success();

    // Closed input cancels.
    let no_input = env.run(&["task", "delete", "1"]).success();
    assert!(no_input.contains("Delete task 1 \"Target\"? [y/N]"));
    assert!(no_input.contains("Cancelled. Task 1 was not deleted."));

    // Empty, "n" and unrecognized answers cancel.
    for answer in ["\n", "n\n", "no\n", "sure\n"] {
        let output = env
            .run_with_input(&["task", "delete", "1"], answer)
            .success();
        assert!(
            output.contains("Cancelled"),
            "answer {answer:?} should cancel"
        );
    }
    assert_eq!(count_rows(&env.database_path(), "tasks"), 1);

    let output = env
        .run_with_input(&["task", "delete", "1"], "y\n")
        .success();
    assert!(output.contains("Deleted task 1"));
    assert_eq!(count_rows(&env.database_path(), "tasks"), 0);
}

#[test]
fn deleting_a_missing_task_fails_without_asking() {
    let env = TestEnv::new("task-delete-missing");

    let run = env.run_with_input(&["task", "delete", "5"], "y\n");

    assert!(!run.stdout.contains("[y/N]"));
    assert!(run.failure().contains("task 5 does not exist"));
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

#[test]
fn note_search_finds_titles_and_content_ignoring_case() {
    let env = TestEnv::new("note-search");
    env.run(&["note", "add", "Borrow checker notes", "-t", "Rust ideas"])
        .success();
    env.run(&[
        "note",
        "add",
        "Milk\nAlso learn RUST macros",
        "-t",
        "Weekend",
    ])
    .success();
    env.run(&["note", "add", "Buy milk", "-t", "Shopping"])
        .success();

    let found = env.run(&["note", "search", "rust"]).success();
    assert!(found.contains("2 notes match \"rust\":"));
    assert!(squash(&found).contains("1 Rust ideas"));
    assert!(squash(&found).contains("2 Weekend"));
    // A content-only match shows the matching line.
    assert!(found.contains("Also learn RUST macros"));
    assert!(!found.contains("Shopping"));

    let none = env.run(&["note", "search", "python"]).success();
    assert!(none.contains("No notes match \"python\"."));

    assert!(
        env.run(&["note", "search", "  "])
            .failure()
            .contains("search text cannot be empty")
    );
    env.run(&["note", "search"]).usage_error();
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

    for action in ["show", "check", "undo", "history", "archive", "unarchive"] {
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

#[test]
fn habit_unarchive_restores_the_same_habit_and_history() {
    let env = TestEnv::new("habit-unarchive");
    env.run(&["habit", "add", "Reading", "-d", "20 pages"])
        .success();
    env.run(&["habit", "check", "1"]).success();
    env.run(&["habit", "archive", "1"]).success();
    assert!(
        env.run(&["habit", "list"])
            .success()
            .contains("No active habits")
    );

    let output = env.run(&["habit", "unarchive", "1"]).success();

    assert!(output.contains("Habit 1 is active: Reading"));
    assert!(squash(&env.run(&["habit", "list"]).success()).contains("1 Reading (20 pages)"));
    let show = squash(&env.run(&["habit", "show", "1"]).success());
    assert!(show.contains("Status: active"));
    assert!(show.contains("Total days: 1"));
    assert_eq!(stored_check_ins(&env, 1), [today()]);
    assert_eq!(count_rows(&env.database_path(), "habits"), 1);

    // Restoring an active habit again is harmless.
    env.run(&["habit", "unarchive", "1"]).success();
    assert_eq!(count_rows(&env.database_path(), "habits"), 1);
}

#[test]
fn habit_undo_removes_only_todays_check_in() {
    let env = TestEnv::new("habit-undo");
    env.run(&["habit", "add", "Reading"]).success();
    env.run(&["habit", "add", "Exercise"]).success();
    let yesterday = days_ago(1);
    insert_check_in(&env, 1, yesterday);
    env.run(&["habit", "check", "1"]).success();
    env.run(&["habit", "check", "2"]).success();
    assert!(
        env.run(&["habit", "check", "1"])
            .success()
            .contains("Current streak: 2 days")
    );

    let output = env.run(&["habit", "undo", "1"]).success();

    assert!(output.contains(&format!(
        "Removed the check-in for \"Reading\" on {}",
        today()
    )));
    // Yesterday still counts, because today isn't over yet.
    assert!(output.contains("Current streak: 1 day"));
    assert_eq!(stored_check_ins(&env, 1), [yesterday.to_string()]);
    assert_eq!(stored_check_ins(&env, 2), [today()]);

    // A second undo finds nothing and changes nothing.
    let again = env.run(&["habit", "undo", "1"]).success();
    assert!(again.contains(&format!(
        "has no check-in for {}. Nothing changed.",
        today()
    )));
    assert_eq!(stored_check_ins(&env, 1), [yesterday.to_string()]);

    // Checking in again works, and duplicates are still prevented.
    env.run(&["habit", "check", "1"]).success();
    assert!(
        env.run(&["habit", "check", "1"])
            .success()
            .contains("already checked in")
    );
    assert_eq!(stored_check_ins(&env, 1).len(), 2);
}

#[test]
fn habit_undo_refuses_archived_habits() {
    let env = TestEnv::new("habit-undo-archived");
    env.run(&["habit", "add", "Reading"]).success();
    env.run(&["habit", "check", "1"]).success();
    env.run(&["habit", "archive", "1"]).success();

    let error = env.run(&["habit", "undo", "1"]).failure();

    assert!(error.contains("habit 1 is archived"));
    assert!(error.contains("life habit unarchive 1"));
    assert_eq!(stored_check_ins(&env, 1), [today()]);
}

#[test]
fn habit_history_lists_dates_oldest_first_with_totals() {
    let env = TestEnv::new("habit-history");
    env.run(&["habit", "add", "Reading"]).success();

    assert!(
        env.run(&["habit", "history", "1"])
            .success()
            .contains("\"Reading\" has no check-ins yet.")
    );

    env.run(&["habit", "check", "1"]).success();
    let one = squash(&env.run(&["habit", "history", "1"]).success());
    assert!(one.contains("Check-ins: 1 Current streak: 1 day Longest streak: 1 day"));

    // Added out of order: 5 days ago, then 1 and 2 days ago.
    for days in [5, 1, 2] {
        insert_check_in(&env, 1, days_ago(days));
    }
    let history = env.run(&["habit", "history", "1"]).success();
    assert!(
        squash(&history).contains("Check-ins: 4 Current streak: 3 days Longest streak: 3 days")
    );
    // Date lines are the indented ones, e.g. "  2026-11-27  Fri".
    let listed: Vec<&str> = history
        .lines()
        .filter(|line| line.starts_with("  "))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let expected: Vec<String> = [5, 2, 1, 0]
        .iter()
        .map(|days| days_ago(*days).to_string())
        .collect();
    assert_eq!(listed, expected);
}

// ---------------------------------------------------------------------------
// Dashboard and statistics
// ---------------------------------------------------------------------------

#[test]
fn dashboard_and_reports_handle_an_empty_database() {
    let env = TestEnv::new("reports-empty");

    let today_output = squash(&env.run(&["today"]).success());
    assert!(today_output.contains(&format!("Date: {}", today())));
    assert!(today_output.contains("Total tasks: 0 Completed: 0 Pending: 0"));
    assert!(today_output.contains("Completed today: 0 Created today: 0"));
    assert!(today_output.contains("No active habits."));
    assert!(today_output.contains("Tasks completed today: 0"));
    assert!(today_output.contains("Habits completed: 0/0 (no data)"));
    assert!(today_output.contains("Nothing tracked yet"));

    assert!(squash(&env.run(&["stats"]).success()).contains("Completion: 0/0 (no data)"));
    let task_stats = squash(&env.run(&["stats", "tasks"]).success());
    assert!(task_stats.contains("Total tasks: 0"));
    assert!(task_stats.contains("Completion: 0/0 (no data)"));
    assert!(
        env.run(&["stats", "habits"])
            .success()
            .contains("No active habits")
    );
    for period in ["weekly", "monthly"] {
        let report = squash(&env.run(&["stats", period]).success());
        assert!(report.contains("Tasks Created: 0 Completed: 0 Pending now: 0"));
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
    assert!(dashboard.contains("Total tasks: 3 Completed: 1 Pending: 2"));
    assert!(dashboard.contains("Completed today: 1 Created today: 3"));
    assert!(dashboard.contains("Reading [Completed]"));
    assert!(dashboard.contains("Exercise [Pending]"));
    assert!(dashboard.contains("Tasks completed today: 1"));
    assert!(dashboard.contains("Habits completed: 1/2 (50%)"));

    let overview = squash(&env.run(&["stats"]).success());
    assert!(overview.contains("Completion: 1/3 (33%)"));
    assert!(overview.contains("Active habits: 2"));
    assert!(overview.contains("Check-ins: 1"));
    assert!(overview.contains("Completion: 1/2 (50%)"));

    let tasks = squash(&env.run(&["stats", "tasks"]).success());
    assert!(tasks.contains("Total tasks: 3 Completed: 1 Pending: 2 Completion: 1/3 (33%)"));
    assert!(tasks.contains("This week ("));
    assert!(tasks.contains(") Created: 3 Completed: 1 This month ("));

    // Columns: ID, name, current streak, longest streak, days, completion.
    let habits = squash(&env.run(&["stats", "habits"]).success());
    assert!(habits.contains("1 Reading 1 1 1 1/1 (100%)"));
    assert!(habits.contains("2 Exercise 0 0 0 0/1 (0%)"));
    assert!(habits.contains("All habits: 1/2 (50%)"));

    for (period, title) in [("weekly", "WEEKLY REPORT"), ("monthly", "MONTHLY REPORT")] {
        let report = squash(&env.run(&["stats", period]).success());
        assert!(report.contains(title));
        assert!(report.contains("Tasks Created: 3 Completed: 1 Pending now: 2"));
        assert!(report.contains("Reading 1/1 (100%)"));
        assert!(report.contains("All habits 1/2 (50%)"));
    }
}

#[test]
fn dashboard_and_reports_use_completion_dates_not_creation_dates() {
    let env = TestEnv::new("reports-completion-dates");
    for title in [
        "Old, done long ago",
        "Old, done today",
        "New pending",
        "Undone",
    ] {
        env.run(&["task", "add", title]).success();
    }
    // Tasks 1 and 2 were created long ago; task 1 was also completed then.
    set_stored_task_times(
        &env,
        1,
        "2020-01-15T12:00:00.000Z",
        Some("2020-01-16T12:00:00.000Z"),
    );
    set_stored_task_times(&env, 2, "2020-01-15T12:00:00.000Z", None);
    // Task 2 is completed today; task 4 is completed and then undone.
    env.run(&["task", "done", "2"]).success();
    env.run(&["task", "done", "4"]).success();
    env.run(&["task", "undo", "4"]).success();

    let dashboard = squash(&env.run(&["today"]).success());
    assert!(dashboard.contains("Total tasks: 4 Completed: 2 Pending: 2"));
    // Completed today: only task 2 (created years ago). Created today: 3 and 4.
    assert!(dashboard.contains("Completed today: 1 Created today: 2"));

    for period in ["weekly", "monthly"] {
        let report = squash(&env.run(&["stats", period]).success());
        assert!(
            report.contains("Tasks Created: 2 Completed: 1 Pending now: 2"),
            "{period} report: {report}"
        );
    }
    let task_stats = squash(&env.run(&["stats", "tasks"]).success());
    assert!(task_stats.contains("Total tasks: 4 Completed: 2 Pending: 2"));
    assert!(task_stats.contains(") Created: 2 Completed: 1 This month ("));
}

#[test]
fn show_commands_display_local_times_not_raw_utc() {
    let env = TestEnv::new("local-timestamps");
    env.run(&["task", "add", "Task"]).success();
    env.run(&["task", "done", "1"]).success();
    env.run(&["note", "add", "Note"]).success();
    env.run(&["habit", "add", "Habit"]).success();
    let now = Local::now();

    for args in [
        ["task", "show", "1"],
        ["note", "show", "1"],
        ["habit", "show", "1"],
    ] {
        let show = squash(&env.run(&args).success());
        // Stored form is e.g. 2026-11-27T14:24:05.807Z; shown form is local
        // "YYYY-MM-DD HH:MM".
        assert!(
            show.contains(&format!("Created: {}", now.format("%Y-%m-%d"))),
            "{show}"
        );
        assert!(
            !show.contains(&format!("{}T", now.format("%Y-%m-%d"))),
            "{show}"
        );
    }
    let task = squash(&env.run(&["task", "show", "1"]).success());
    assert!(task.contains(&format!("Completed: {}", now.format("%Y-%m-%d"))));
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
fn concurrent_processes_starting_on_a_new_database_all_succeed() {
    const PROCESSES: usize = 6;
    let env = TestEnv::new("concurrent-processes");

    // All processes are started before any is waited for, so they create
    // and migrate the brand-new database at the same time.
    let children: Vec<_> = (0..PROCESSES)
        .map(|index| {
            env.command(&["task", "add", &format!("Task from process {index}")])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("the life executable should start")
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "a concurrent process failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let connection = open_read_only(&env.database_path());
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 5);
    assert_eq!(count_rows(&env.database_path(), "tasks"), PROCESSES as i64);
}

/// `life task list | head -1`: the reader closes the pipe after one line.
#[test]
fn output_closed_early_by_the_reader_exits_quietly() {
    let env = TestEnv::new("broken-pipe");
    env.run(&["today"]).success();
    {
        let mut connection = Connection::open(env.database_path()).unwrap();
        let transaction = connection.transaction().unwrap();
        for index in 0..50_000 {
            transaction
                .execute(
                    "INSERT INTO tasks (title) VALUES (?1)",
                    [format!("Task {index}")],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
    }

    let mut child = env
        .command(&["task", "list"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first_bytes = [0u8; 64];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut first_bytes).unwrap();
    drop(child.stdout.take()); // stop reading, like `head`
    let output = child.wait_with_output().unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "no panic message expected");
}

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
    let default_database = env.data_folder().join("lifeos.db");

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
        .env_remove("HOME")
        .env_remove("XDG_DATA_HOME")
        .current_dir(&empty_folder);

    let error = run(command, "").failure();

    let variable = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    };
    assert!(error.contains(&format!("neither LIFEOS_DB nor {variable} is set")));
    assert_eq!(fs::read_dir(&empty_folder).unwrap().count(), 0);
}

/// SQLite gives ":memory:" and "file:..." names special meanings (an
/// in-memory database). LifeOS must never report success for data it then
/// throws away: such names are plain files (or an error, on Windows where
/// ':' isn't allowed in file names), never in-memory databases.
#[test]
fn special_sqlite_names_never_silently_lose_data() {
    let env = TestEnv::new("special-names");

    for name in [":memory:", "file:x.db?mode=memory"] {
        let mut add = env.command(&["task", "add", "Keep me"]);
        add.env("LIFEOS_DB", name);
        let added = run(add, "");
        if added.code == Some(0) {
            let mut list = env.command(&["task", "list"]);
            list.env("LIFEOS_DB", name);
            let listed = run(list, "").success();
            assert!(listed.contains("Keep me"), "{name:?} lost the task");
        } else {
            assert!(added.failure().contains("Failed to open SQLite database"));
        }
    }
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

// ---------------------------------------------------------------------------
// Restore
// ---------------------------------------------------------------------------

/// Extracts the path after `prefix` in the output. The prefix may follow a
/// prompt on the same line, because piped answers are not echoed.
fn path_after(stdout: &str, prefix: &str) -> PathBuf {
    let line = stdout
        .lines()
        .find_map(|line| line.split_once(prefix).map(|(_, path)| path))
        .unwrap_or_else(|| panic!("output should contain {prefix:?}:\n{stdout}"));
    PathBuf::from(line.trim())
}

#[test]
fn restore_replaces_data_after_yes_and_keeps_a_safety_copy() {
    let env = TestEnv::new("restore-yes");
    env.run(&["task", "add", "In the backup"]).success();
    env.run(&["note", "add", "Backed-up note"]).success();
    let backup = backup_path_from(&env.run(&["backup"]).success());
    env.run(&["task", "add", "Added after backup"]).success();
    let backup_str = backup.to_str().unwrap();

    let output = env
        .run_with_input(&["restore", backup_str], "y\n")
        .success();

    assert!(output.contains("Replace ALL current data with this backup? [y/N]"));
    assert!(squash(&output).contains("Tasks 2 1"));
    assert!(output.contains("Restore complete"));
    let list = env.run(&["task", "list"]).success();
    assert!(list.contains("In the backup"));
    assert!(!list.contains("Added after backup"));
    assert_eq!(count_rows(&env.database_path(), "notes"), 1);

    // The data from just before the restore was saved, and restoring that
    // safety copy undoes the restore.
    let safety = path_after(&output, "Saved the current data to: ");
    let safety_name = safety.file_name().unwrap().to_string_lossy().into_owned();
    assert!(safety_name.starts_with("lifeos-pre-restore-"));
    assert_eq!(count_rows(&safety, "tasks"), 2);
    let undo = env
        .run_with_input(&["restore", safety.to_str().unwrap()], "yes\n")
        .success();
    assert!(undo.contains("Restore complete"));
    assert!(
        env.run(&["task", "list"])
            .success()
            .contains("Added after backup")
    );
}

#[test]
fn restore_changes_nothing_unless_confirmed() {
    let env = TestEnv::new("restore-no");
    env.run(&["task", "add", "Original"]).success();
    let backup = backup_path_from(&env.run(&["backup"]).success());
    env.run(&["task", "add", "Newer"]).success();
    let before = fs::read(env.database_path()).unwrap();

    for answer in ["", "n\n", "\n"] {
        let output = env
            .run_with_input(&["restore", backup.to_str().unwrap()], answer)
            .success();
        assert!(output.contains("Cancelled. Your database was not changed."));
    }

    assert_eq!(fs::read(env.database_path()).unwrap(), before);
    // No safety copy is made when nothing is restored.
    let backups = fs::read_dir(backup.parent().unwrap()).unwrap().count();
    assert_eq!(backups, 1);
}

#[test]
fn restore_refuses_unusable_files_before_asking() {
    let env = TestEnv::new("restore-refuse");
    env.run(&["task", "add", "Precious"]).success();
    let before = fs::read(env.database_path()).unwrap();

    let text_file = env.root.join("not a backup.db");
    fs::write(&text_file, "hello").unwrap();
    let foreign = env.root.join("other app.db");
    Connection::open(&foreign)
        .unwrap()
        .execute_batch("CREATE TABLE photos (id INTEGER PRIMARY KEY);")
        .unwrap();
    let missing = env.root.join("missing.db");
    let live = env.database_path();

    for (file, reason) in [
        (&text_file, "not a usable LifeOS backup"),
        (&foreign, "not a LifeOS database"),
        (&missing, "does not exist"),
        (&live, "is the LifeOS database itself"),
    ] {
        let run = env.run_with_input(&["restore", file.to_str().unwrap()], "y\n");
        assert!(
            !run.stdout.contains("[y/N]"),
            "{file:?} should fail before asking"
        );
        let error = run.failure();
        assert!(error.contains(reason), "{file:?}: {error}");
        assert!(error.contains("Restore cancelled; your database was not changed"));
    }

    assert_eq!(fs::read(env.database_path()).unwrap(), before);
    assert_eq!(fs::read(&text_file).unwrap(), b"hello");
    assert!(!missing.exists());
    env.run(&["restore"]).usage_error();
}

/// A database with one task, a backup of it, then a second task: restoring
/// the backup is visible as the task count going from 2 back to 1.
fn env_with_backup(name: &str) -> (TestEnv, PathBuf) {
    let env = TestEnv::new(name);
    env.run(&["task", "add", "In the backup"]).success();
    let backup = backup_path_from(&env.run(&["backup"]).success());
    env.run(&["task", "add", "Only in the live data"]).success();
    (env, backup)
}

/// How many restore safety copies exist next to the database.
fn safety_copies(env: &TestEnv) -> usize {
    let backups = env.database_path().with_file_name("backups");
    fs::read_dir(backups)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("lifeos-pre-restore-")
        })
        .count()
}

/// Reads the child's stdout until `marker` has appeared.
fn read_until(stdout: &mut std::process::ChildStdout, marker: &str) -> String {
    let mut seen = Vec::new();
    let mut chunk = [0u8; 256];
    while !String::from_utf8_lossy(&seen).contains(marker) {
        let read = std::io::Read::read(stdout, &mut chunk).unwrap();
        assert!(read > 0, "output ended before {marker:?}: {seen:?}");
        seen.extend_from_slice(&chunk[..read]);
    }
    String::from_utf8_lossy(&seen).into_owned()
}

#[test]
fn restore_with_closed_output_fails_before_changing_anything() {
    let (env, backup) = env_with_backup("restore-closed-output");
    let before = fs::read(env.database_path()).unwrap();

    // A pipe whose reading end is already closed: every write fails.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut child = env
        .command(&["restore", backup.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y\n").unwrap();
    let output = child.wait_with_output().unwrap();
    let error = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains("Restore cancelled"), "{error}");
    assert!(error.contains("your database was not changed"), "{error}");
    assert_eq!(fs::read(env.database_path()).unwrap(), before);
    assert_eq!(safety_copies(&env), 0, "no safety copy before the failure");
}

#[test]
fn restore_whose_output_closes_at_the_prompt_does_not_replace_data() {
    let (env, backup) = env_with_backup("restore-closed-at-prompt");
    let before = fs::read(env.database_path()).unwrap();
    let mut child = env
        .command(&["restore", backup.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // The child is now waiting for an answer; nothing more can be written
    // until it gets one, so closing here is deterministic.
    read_until(child.stdout.as_mut().unwrap(), "[y/N] ");
    drop(child.stdout.take());
    child.stdin.take().unwrap().write_all(b"y\n").unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Its next line was "Saved the current data to: ...", written after
    // the safety copy and before the replacement.
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("the restore was not started"), "{stderr}");
    assert!(stderr.contains("your database was not changed"), "{stderr}");
    assert!(!stderr.contains("Restore complete"), "{stderr}");
    assert_eq!(fs::read(env.database_path()).unwrap(), before);
    assert_eq!(safety_copies(&env), 1);
}

#[test]
fn restore_never_claims_success_it_cannot_report() {
    // The output closes right after the safety-copy line, while the restore
    // runs. Either the restore finished and said so in time (exit 0), or
    // it finished and the error says so (with the undo command). Never a
    // silent success, and never an error for a restore that did happen.
    for round in 0..5 {
        let (env, backup) = env_with_backup(&format!("restore-closed-late-{round}"));
        let mut child = env
            .command(&["restore", backup.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"y\n").unwrap();
        read_until(
            child.stdout.as_mut().unwrap(),
            "Saved the current data to: ",
        );
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);

        assert_eq!(
            count_rows(&env.database_path(), "tasks"),
            1,
            "the restore ran once the safety copy was announced"
        );
        match output.status.code() {
            Some(0) => assert!(stderr.is_empty(), "{stderr}"),
            Some(1) => {
                assert!(stderr.contains("The restore completed"), "{stderr}");
                assert!(stderr.contains("life restore \""), "{stderr}");
            }
            other => panic!("unexpected exit code {other:?}: {stderr}"),
        }
    }
}

#[test]
fn restore_stops_unchanged_when_the_safety_copy_cannot_be_written() {
    let env = TestEnv::new("restore-no-safety-copy");
    env.run(&["task", "add", "Original"]).success();
    let backup = backup_path_from(&env.run(&["backup"]).success());
    env.run(&["task", "add", "Newer"]).success();
    // The configured backups folder can't be created: a file is in the way.
    let blocker = env.root.join("blocker");
    fs::write(&blocker, "a file").unwrap();
    env.write_config(&format!(
        "backup_dir = {}\n",
        blocker.join("backups").display()
    ));
    let before = fs::read(env.database_path()).unwrap();

    let error = env
        .run_with_input(&["restore", backup.to_str().unwrap()], "y\n")
        .failure();

    assert!(error.contains("could not save a copy of the current database first"));
    assert!(error.contains("your database was not changed"));
    assert_eq!(fs::read(env.database_path()).unwrap(), before);
}

/// Kills `life restore` while it is replacing the data (the moment SQLite's
/// rollback journal appears next to the database), like a crash or power
/// cut. The database must then hold either all the old data or all the
/// backup's data: never a mix, never a broken file.
#[test]
fn a_restore_killed_part_way_leaves_old_or_new_data_never_a_mix() {
    let env = TestEnv::new("restore-killed");
    env.run(&["today"]).success();
    {
        // A big database, so the copy takes long enough to be interrupted.
        let mut connection = Connection::open(env.database_path()).unwrap();
        let transaction = connection.transaction().unwrap();
        let body = "lorem ipsum ".repeat(200);
        for index in 0..15_000 {
            transaction
                .execute(
                    "INSERT INTO notes (title, content) VALUES (?1, ?2)",
                    rusqlite::params![format!("Note {index}"), body],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
    }
    let backup = backup_path_from(&env.run(&["backup"]).success());
    // The live data now differs from the backup by one task.
    env.run(&["task", "add", "Only in the live data"]).success();

    let journal = {
        let mut name = env.database_path().into_os_string();
        name.push("-journal");
        PathBuf::from(name)
    };
    let mut child = env
        .command(&["restore", backup.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y\n").unwrap();
    let mut interrupted = false;
    loop {
        if journal.exists() {
            interrupted = child.kill().is_ok();
            break;
        }
        if child.try_wait().unwrap().is_some() {
            break; // finished before we caught it; still a valid outcome
        }
        std::thread::yield_now();
    }
    child.wait().unwrap();
    eprintln!("restore interrupted mid-copy: {interrupted}");

    // The next command recovers the file (SQLite rolls back the journal).
    let tasks = env.run(&["task", "list"]).success();
    let connection = open_read_only(&env.database_path());
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let notes = count_rows(&env.database_path(), "notes");
    assert_eq!(notes, 15_000);
    let task_count = count_rows(&env.database_path(), "tasks");
    eprintln!(
        "after recovery: {}",
        if task_count == 1 {
            "old data (rolled back)"
        } else {
            "backup data (completed)"
        }
    );
    assert!(
        (task_count == 1 && tasks.contains("Only in the live data")) || task_count == 0,
        "mixed state: {task_count} tasks"
    );
}

// ---------------------------------------------------------------------------
// Configuration and diagnostics
// ---------------------------------------------------------------------------

#[test]
fn db_option_overrides_lifeos_db() {
    let env = TestEnv::new("db-option");
    let chosen = env.root.join("chosen.db");

    env.run(&[
        "--db",
        chosen.to_str().unwrap(),
        "task",
        "add",
        "Via option",
    ])
    .success();
    // The option is global, so it also works after the subcommand.
    env.run(&["task", "list", "--db", chosen.to_str().unwrap()])
        .success();

    assert_eq!(count_rows(&chosen, "tasks"), 1);
    assert!(!env.database_path().exists());
}

#[test]
fn config_file_sets_database_and_backup_folder_below_lifeos_db() {
    let env = TestEnv::new("config-file");
    let from_file = env.root.join("from config").join("life.db");
    let backups = env.root.join("my backups");
    env.write_config(&format!(
        "# LifeOS settings\ndatabase = {}\nbackup_dir = \"{}\"\n",
        from_file.display(),
        backups.display()
    ));

    // LIFEOS_DB still wins over the config file...
    env.run(&["task", "add", "In LIFEOS_DB"]).success();
    assert_eq!(count_rows(&env.database_path(), "tasks"), 1);

    // ...and without it, the config file's database is used.
    let mut command = env.command(&["task", "add", "In config database"]);
    command.env_remove("LIFEOS_DB");
    run(command, "").success();
    assert_eq!(count_rows(&from_file, "tasks"), 1);

    // Default backups go to the configured folder.
    let backup = backup_path_from(&env.run(&["backup"]).success());
    assert_eq!(
        fs::canonicalize(backup.parent().unwrap()).unwrap(),
        fs::canonicalize(&backups).unwrap()
    );

    let shown = squash(&env.run(&["config"]).success());
    assert!(shown.contains(&format!("Database: {}", env.database_path().display())));
    assert!(shown.contains("(from LIFEOS_DB environment variable)"));
    assert!(shown.contains(&format!("{} (from config file)", backups.display())));
}

#[test]
fn invalid_config_file_is_a_clear_error_and_is_never_rewritten() {
    let env = TestEnv::new("config-invalid");
    let text = "databse = C:\\typo.db\n";
    env.write_config(text);

    let error = env.run(&["today"]).failure();

    assert!(error.contains("Invalid config file"));
    assert!(error.contains("line 1: unknown setting `databse`"));
    assert_eq!(
        fs::read_to_string(env.data_folder().join("config.txt")).unwrap(),
        text
    );
    assert!(!env.database_path().exists());
}

#[test]
fn config_command_reports_paths_without_creating_anything() {
    let env = TestEnv::new("config-command");

    let shown = squash(&env.run(&["config"]).success());

    assert!(shown.contains(&format!(
        "Config file: {} (not created; defaults apply)",
        env.data_folder().join("config.txt").display()
    )));
    assert!(shown.contains("(from LIFEOS_DB environment variable)"));
    assert!(!env.database_path().exists());
    assert!(!env.data_folder().exists());
}

#[test]
fn verbose_diagnostics_go_to_stderr_without_user_content() {
    let env = TestEnv::new("verbose");

    let run = env.run(&["--verbose", "task", "add", "Secret plan"]);

    assert!(run.stderr.contains("[life] LifeOS"));
    assert!(
        run.stderr
            .contains("Applying database migration 001_create_tasks")
    );
    assert!(
        run.stderr
            .contains(&env.database_path().display().to_string())
    );
    assert!(!run.stderr.contains("Secret plan"));
    let stdout = run.success();
    assert!(!stdout.contains("[life]"));
    assert!(stdout.contains("Added task 1: Secret plan"));

    // No command logs what the user wrote, even with --verbose.
    let secrets = ["Secret plan", "Diary entry", "Private title", "Therapy"];
    let mut stderr = String::new();
    for args in [
        &["note", "add", "Diary entry", "-t", "Private title"][..],
        &["habit", "add", "Therapy"],
        &["habit", "check", "1"],
        &["note", "search", "Diary"],
        &["task", "list"],
        &["today"],
        &["stats", "habits"],
    ] {
        let mut verbose_args = vec!["--verbose"];
        verbose_args.extend_from_slice(args);
        let run = env.run(&verbose_args);
        stderr.push_str(&run.stderr);
        run.success();
    }
    let backup_run = env.run(&["--verbose", "backup"]);
    stderr.push_str(&backup_run.stderr);
    let backup = backup_path_from(&backup_run.success());
    let restore_run =
        env.run_with_input(&["--verbose", "restore", backup.to_str().unwrap()], "y\n");
    stderr.push_str(&restore_run.stderr);
    restore_run.success();
    assert!(stderr.contains("[life] Writing backup to"));
    assert!(stderr.contains("passed checks"));
    for secret in secrets {
        assert!(
            !stderr.contains(secret),
            "stderr leaked {secret:?}:\n{stderr}"
        );
    }

    // Without --verbose, stderr stays empty.
    let quiet = env.run(&["task", "list"]);
    assert!(quiet.stderr.is_empty());
    quiet.success();
}
