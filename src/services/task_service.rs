use chrono::NaiveDate;
use rusqlite::Connection;
use thiserror::Error;

use crate::models::{Task, TaskFilter, TaskSort};
use crate::repositories::TaskRepository;

#[derive(Debug, Error)]
pub enum TaskError {
    #[error("task title cannot be empty")]
    EmptyTitle,

    #[error("task {0} does not exist")]
    NotFound(i64),

    #[error(
        "invalid due date \"{0}\": use YYYY-MM-DD (e.g. 2026-12-01), \"today\" or \"tomorrow\""
    )]
    InvalidDueDate(String),

    #[error("database operation failed")]
    Database(#[from] rusqlite::Error),
}

/// Task business rules: validates input and turns missing records into errors.
pub struct TaskService<'a> {
    repository: TaskRepository<'a>,
}

impl<'a> TaskService<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self {
            repository: TaskRepository::new(connection),
        }
    }

    /// Creates a task. Leading and trailing whitespace is removed from the title.
    /// The due date is optional.
    pub fn add_task(&self, title: &str, due_date: Option<NaiveDate>) -> Result<Task, TaskError> {
        let title = validate_title(title)?;
        Ok(self.repository.create(title, due_date)?)
    }

    /// Changes the title and/or due date (`Some(None)` removes the due date)
    /// in one update. Completion state and `completed_at` are left as they are.
    pub fn edit_task(
        &self,
        id: i64,
        title: Option<&str>,
        due_date: Option<Option<NaiveDate>>,
    ) -> Result<Task, TaskError> {
        let title = title.map(validate_title).transpose()?;
        self.repository
            .update(id, title, due_date)?
            .ok_or(TaskError::NotFound(id))
    }

    /// Every task, oldest first. A shorthand for tests.
    #[cfg(test)]
    pub fn list_tasks(&self) -> Result<Vec<Task>, TaskError> {
        self.find_tasks(TaskFilter::All, TaskSort::Id)
    }

    pub fn find_tasks(&self, filter: TaskFilter, sort: TaskSort) -> Result<Vec<Task>, TaskError> {
        Ok(self.repository.list(filter, sort)?)
    }

    pub fn get_task(&self, id: i64) -> Result<Task, TaskError> {
        self.repository.get(id)?.ok_or(TaskError::NotFound(id))
    }

    /// Marks a task as completed. Completing it again is a harmless no-op.
    pub fn complete_task(&self, id: i64) -> Result<Task, TaskError> {
        self.repository.complete(id)?.ok_or(TaskError::NotFound(id))
    }

    /// Marks a completed task as pending again, clearing its completion time.
    /// Like completing, undoing an already pending task is a harmless no-op.
    pub fn undo_task(&self, id: i64) -> Result<Task, TaskError> {
        self.repository.reopen(id)?.ok_or(TaskError::NotFound(id))
    }

    pub fn delete_task(&self, id: i64) -> Result<(), TaskError> {
        if self.repository.delete(id)? {
            Ok(())
        } else {
            Err(TaskError::NotFound(id))
        }
    }
}

/// Reads a due date typed by the user: `YYYY-MM-DD`, `today` or `tomorrow`
/// (any letter case), relative to the local `today`.
pub fn parse_due_date(text: &str, today: NaiveDate) -> Result<NaiveDate, TaskError> {
    let text = text.trim();
    match text.to_ascii_lowercase().as_str() {
        "today" => return Ok(today),
        "tomorrow" => {
            return today
                .succ_opt()
                .ok_or(TaskError::InvalidDueDate(text.into()));
        }
        _ => {}
    }
    // Exactly YYYY-MM-DD, so "2026-1-5" or "01/12/2026" can't be misread.
    let well_formed = text.len() == 10
        && text.char_indices().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !well_formed {
        return Err(TaskError::InvalidDueDate(text.into()));
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| TaskError::InvalidDueDate(text.into()))
}

/// Returns the trimmed title, or an error if nothing is left.
fn validate_title(title: &str) -> Result<&str, TaskError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(TaskError::EmptyTitle);
    }
    Ok(title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::database::test_support::{TempDatabaseFile, set_task_times};
    use chrono::{DateTime, Days, Local, NaiveDateTime, TimeZone, Utc};

    fn test_database() -> Database {
        Database::in_memory().expect("in-memory database should open")
    }

    /// Noon, seven days ago, local time.
    fn a_week_ago() -> NaiveDateTime {
        (Local::now().date_naive() - Days::new(7))
            .and_hms_opt(12, 0, 0)
            .expect("noon is a valid time")
    }

    fn utc(local: NaiveDateTime) -> DateTime<Utc> {
        Local
            .from_local_datetime(&local)
            .single()
            .expect("noon is never ambiguous")
            .with_timezone(&Utc)
    }

    // ---- creation ----

    #[test]
    fn add_task_creates_incomplete_task_with_id_and_timestamps() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let task = service.add_task("Study Rust", None).unwrap();

        assert_eq!(task.id, 1);
        assert_eq!(task.title, "Study Rust");
        assert!(!task.completed);
        assert_eq!(task.completed_at, None);
        assert_eq!(task.created_at, task.updated_at);
    }

    #[test]
    fn add_task_assigns_increasing_ids() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let first = service.add_task("First", None).unwrap();
        let second = service.add_task("Second", None).unwrap();

        assert_eq!(second.id, first.id + 1);
    }

    #[test]
    fn add_task_trims_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let task = service.add_task("  Study Rust  ", None).unwrap();

        assert_eq!(task.title, "Study Rust");
    }

    #[test]
    fn add_task_rejects_empty_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.add_task("", None);

        assert!(matches!(result, Err(TaskError::EmptyTitle)));
    }

    #[test]
    fn add_task_rejects_whitespace_only_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.add_task("   \t\n", None);

        assert!(matches!(result, Err(TaskError::EmptyTitle)));
        assert!(service.list_tasks().unwrap().is_empty());
    }

    // ---- retrieval ----

    #[test]
    fn get_task_returns_existing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let created = service.add_task("Study Rust", None).unwrap();

        let fetched = service.get_task(created.id).unwrap();

        assert_eq!(fetched, created);
    }

    #[test]
    fn get_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.get_task(42);

        assert!(matches!(result, Err(TaskError::NotFound(42))));
    }

    #[test]
    fn list_tasks_returns_all_tasks_in_creation_order() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        service.add_task("First", None).unwrap();
        service.add_task("Second", None).unwrap();
        service.add_task("Third", None).unwrap();

        let titles: Vec<String> = service
            .list_tasks()
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect();

        assert_eq!(titles, ["First", "Second", "Third"]);
    }

    #[test]
    fn list_tasks_returns_empty_list_when_no_tasks_exist() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        assert!(service.list_tasks().unwrap().is_empty());
    }

    // ---- completion ----

    #[test]
    fn complete_task_marks_task_completed() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();

        let completed = service.complete_task(task.id).unwrap();

        assert!(completed.completed);
        assert!(service.get_task(task.id).unwrap().completed);
    }

    #[test]
    fn complete_task_twice_is_safe_and_keeps_completion_time() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();

        let first = service.complete_task(task.id).unwrap();
        let second = service.complete_task(task.id).unwrap();

        assert!(second.completed);
        assert_eq!(second.updated_at, first.updated_at);
        assert_eq!(second.completed_at, first.completed_at);
    }

    #[test]
    fn complete_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.complete_task(42);

        assert!(matches!(result, Err(TaskError::NotFound(42))));
    }

    #[test]
    fn complete_task_records_completion_time() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        set_task_times(&database, task.id, a_week_ago(), None);

        let completed = service.complete_task(task.id).unwrap();

        let completed_at = completed.completed_at.expect("completed_at should be set");
        assert!(completed_at > utc(a_week_ago()));
        // Set in the same statement, so both are the same instant.
        assert_eq!(completed.updated_at, completed_at);
        assert_eq!(service.get_task(task.id).unwrap(), completed);
    }

    // ---- undo ----

    #[test]
    fn undo_task_makes_task_pending_and_clears_completion_time() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        set_task_times(&database, task.id, a_week_ago(), Some(a_week_ago()));

        let undone = service.undo_task(task.id).unwrap();

        assert!(!undone.completed);
        assert_eq!(undone.completed_at, None);
        assert!(undone.updated_at > utc(a_week_ago()));
        assert_eq!(service.get_task(task.id).unwrap(), undone);
    }

    #[test]
    fn undo_on_pending_task_changes_nothing() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        set_task_times(&database, task.id, a_week_ago(), None);
        let before = service.get_task(task.id).unwrap();

        let after = service.undo_task(task.id).unwrap();

        assert_eq!(after, before);
    }

    #[test]
    fn undo_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        assert!(matches!(
            service.undo_task(42),
            Err(TaskError::NotFound(42))
        ));
    }

    #[test]
    fn completing_and_undoing_repeatedly_keeps_state_consistent() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        // An old completion, to prove re-completing records a fresh time.
        set_task_times(&database, task.id, a_week_ago(), Some(a_week_ago()));

        for _ in 0..3 {
            let undone = service.undo_task(task.id).unwrap();
            assert!(!undone.completed);
            assert_eq!(undone.completed_at, None);

            let done = service.complete_task(task.id).unwrap();
            assert!(done.completed);
            let completed_at = done.completed_at.expect("completed_at should be set");
            assert!(completed_at > utc(a_week_ago()));
        }
        assert_eq!(service.list_tasks().unwrap().len(), 1);
    }

    // ---- editing ----

    #[test]
    fn edit_pending_task_changes_title_and_updated_at_only() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        set_task_times(&database, task.id, a_week_ago(), None);
        let before = service.get_task(task.id).unwrap();

        let edited = service
            .edit_task(task.id, Some("  Study advanced Rust  "), None)
            .unwrap();

        assert_eq!(edited.title, "Study advanced Rust");
        assert!(!edited.completed);
        assert_eq!(edited.completed_at, None);
        assert_eq!(edited.created_at, before.created_at);
        assert!(edited.updated_at > before.updated_at);
    }

    #[test]
    fn edit_completed_task_keeps_completion_state_and_time() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();
        set_task_times(&database, task.id, a_week_ago(), Some(a_week_ago()));
        let before = service.get_task(task.id).unwrap();

        let edited = service
            .edit_task(task.id, Some("Study advanced Rust"), None)
            .unwrap();

        assert!(edited.completed);
        assert_eq!(edited.completed_at, before.completed_at);
        assert!(edited.updated_at > before.updated_at);
    }

    #[test]
    fn edit_task_rejects_empty_and_whitespace_titles() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust", None).unwrap();

        for bad_title in ["", "   ", "\t\n"] {
            assert!(matches!(
                service.edit_task(task.id, Some(bad_title), None),
                Err(TaskError::EmptyTitle)
            ));
        }
        assert_eq!(service.get_task(task.id).unwrap(), task);
    }

    #[test]
    fn edit_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        assert!(matches!(
            service.edit_task(42, Some("New title"), None),
            Err(TaskError::NotFound(42))
        ));
    }

    // ---- due dates ----

    fn date(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn due_dates_are_stored_changed_and_removed_without_touching_the_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let task = service
            .add_task("Pay rent", Some(date("2026-12-01")))
            .unwrap();
        assert_eq!(task.due_date, Some(date("2026-12-01")));

        let moved = service
            .edit_task(task.id, None, Some(Some(date("2026-12-05"))))
            .unwrap();
        assert_eq!(moved.title, "Pay rent");
        assert_eq!(moved.due_date, Some(date("2026-12-05")));

        // Changing only the title keeps the due date.
        let renamed = service.edit_task(task.id, Some("Pay bills"), None).unwrap();
        assert_eq!(renamed.due_date, Some(date("2026-12-05")));

        let cleared = service.edit_task(task.id, None, Some(None)).unwrap();
        assert_eq!(cleared.title, "Pay bills");
        assert_eq!(cleared.due_date, None);
    }

    #[test]
    fn database_rejects_malformed_due_dates() {
        let database = test_database();
        TaskService::new(database.connection())
            .add_task("A", None)
            .unwrap();

        for bad in ["2026-02-30", "tomorrow", "2026-1-5"] {
            let result = database.connection().execute(
                "UPDATE tasks SET due_date = ?1 WHERE id = 1",
                rusqlite::params![bad],
            );
            assert!(result.is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn parse_due_date_accepts_iso_dates_and_relative_words() {
        let today = date("2026-12-31");

        assert_eq!(
            parse_due_date("2027-01-15", today).unwrap(),
            date("2027-01-15")
        );
        assert_eq!(parse_due_date(" Today ", today).unwrap(), today);
        // Across a year boundary.
        assert_eq!(
            parse_due_date("TOMORROW", today).unwrap(),
            date("2027-01-01")
        );
        // Past dates are allowed: the task is simply overdue.
        assert_eq!(
            parse_due_date("2020-02-29", today).unwrap(),
            date("2020-02-29")
        );
    }

    #[test]
    fn parse_due_date_rejects_everything_else() {
        let today = date("2026-11-27");

        for bad in [
            "",
            "2026-02-30",
            "2026-1-5",
            "01/12/2026",
            "2026-12-01x",
            "next week",
            "２０２６-12-01",
        ] {
            assert!(
                matches!(
                    parse_due_date(bad, today),
                    Err(TaskError::InvalidDueDate(_))
                ),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn filters_select_by_status_and_due_date_and_overdue_excludes_completed() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let today = date("2026-11-27");
        let add = |title, due: Option<&str>| service.add_task(title, due.map(date)).unwrap();
        add("No due date", None); // 1
        add("Due yesterday", Some("2026-11-26")); // 2
        add("Due today", Some("2026-11-27")); // 3
        add("Due later", Some("2026-12-10")); // 4
        add("Done, was due last week", Some("2026-11-20")); // 5
        add("Done, due today", Some("2026-11-27")); // 6
        service.complete_task(5).unwrap();
        service.complete_task(6).unwrap();

        let ids = |filter, sort| -> Vec<i64> {
            service
                .find_tasks(filter, sort)
                .unwrap()
                .iter()
                .map(|task| task.id)
                .collect()
        };

        assert_eq!(ids(TaskFilter::All, TaskSort::Id), [1, 2, 3, 4, 5, 6]);
        assert_eq!(ids(TaskFilter::Pending, TaskSort::Id), [1, 2, 3, 4]);
        assert_eq!(ids(TaskFilter::Completed, TaskSort::Id), [5, 6]);
        assert_eq!(ids(TaskFilter::Overdue(today), TaskSort::Id), [2]);
        assert_eq!(ids(TaskFilter::DueOn(today), TaskSort::Id), [3]);
        // Earliest due first, ties by ID, tasks without a due date last.
        assert_eq!(ids(TaskFilter::All, TaskSort::DueDate), [5, 2, 3, 6, 4, 1]);

        let overdue = service.get_task(2).unwrap();
        assert!(overdue.is_overdue(today));
        assert!(!service.get_task(5).unwrap().is_overdue(today));
        assert!(!service.get_task(3).unwrap().is_overdue(today));
    }

    #[test]
    fn completing_and_undoing_keep_the_due_date() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service
            .add_task("Pay rent", Some(date("2026-12-01")))
            .unwrap();

        assert_eq!(
            service.complete_task(task.id).unwrap().due_date,
            task.due_date
        );
        assert_eq!(service.undo_task(task.id).unwrap().due_date, task.due_date);
    }

    // ---- deletion ----

    #[test]
    fn delete_task_removes_only_that_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let keep = service.add_task("Keep me", None).unwrap();
        let remove = service.add_task("Remove me", None).unwrap();

        service.delete_task(remove.id).unwrap();

        assert!(matches!(
            service.get_task(remove.id),
            Err(TaskError::NotFound(_))
        ));
        assert_eq!(service.list_tasks().unwrap(), [keep]);
    }

    #[test]
    fn delete_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.delete_task(42);

        assert!(matches!(result, Err(TaskError::NotFound(42))));
    }

    // ---- persistence ----

    #[test]
    fn tasks_survive_closing_and_reopening_the_database() {
        let temp_file = TempDatabaseFile::new("task-persistence");

        {
            let database = Database::open(temp_file.path()).unwrap();
            let service = TaskService::new(database.connection());
            service.add_task("Persist me", None).unwrap();
            service.add_task("Finish me", None).unwrap();
            service.complete_task(2).unwrap();
        } // `database` is dropped here, closing the connection.

        let database = Database::open(temp_file.path()).unwrap();
        let service = TaskService::new(database.connection());
        let tasks = service.list_tasks().unwrap();

        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].title, "Persist me");
        assert!(!tasks[0].completed);
        assert!(tasks[1].completed);
    }
}
