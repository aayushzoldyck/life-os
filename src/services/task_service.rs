use rusqlite::Connection;
use thiserror::Error;

use crate::models::Task;
use crate::repositories::TaskRepository;

#[derive(Debug, Error)]
pub enum TaskError {
    #[error("task title cannot be empty")]
    EmptyTitle,

    #[error("task {0} does not exist")]
    NotFound(i64),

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
    pub fn add_task(&self, title: &str) -> Result<Task, TaskError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(TaskError::EmptyTitle);
        }

        Ok(self.repository.create(title)?)
    }

    pub fn list_tasks(&self) -> Result<Vec<Task>, TaskError> {
        Ok(self.repository.list()?)
    }

    pub fn get_task(&self, id: i64) -> Result<Task, TaskError> {
        self.repository.get(id)?.ok_or(TaskError::NotFound(id))
    }

    /// Marks a task as completed. Completing it again is a harmless no-op.
    pub fn complete_task(&self, id: i64) -> Result<Task, TaskError> {
        self.repository.complete(id)?.ok_or(TaskError::NotFound(id))
    }

    pub fn delete_task(&self, id: i64) -> Result<(), TaskError> {
        if self.repository.delete(id)? {
            Ok(())
        } else {
            Err(TaskError::NotFound(id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::database::test_support::TempDatabaseFile;

    fn test_database() -> Database {
        Database::in_memory().expect("in-memory database should open")
    }

    // ---- creation ----

    #[test]
    fn add_task_creates_incomplete_task_with_id_and_timestamps() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let task = service.add_task("Study Rust").unwrap();

        assert_eq!(task.id, 1);
        assert_eq!(task.title, "Study Rust");
        assert!(!task.completed);
        assert!(!task.created_at.is_empty());
        assert!(!task.updated_at.is_empty());
    }

    #[test]
    fn add_task_assigns_increasing_ids() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let first = service.add_task("First").unwrap();
        let second = service.add_task("Second").unwrap();

        assert_eq!(second.id, first.id + 1);
    }

    #[test]
    fn add_task_trims_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let task = service.add_task("  Study Rust  ").unwrap();

        assert_eq!(task.title, "Study Rust");
    }

    #[test]
    fn add_task_rejects_empty_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.add_task("");

        assert!(matches!(result, Err(TaskError::EmptyTitle)));
    }

    #[test]
    fn add_task_rejects_whitespace_only_title() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.add_task("   \t\n");

        assert!(matches!(result, Err(TaskError::EmptyTitle)));
        assert!(service.list_tasks().unwrap().is_empty());
    }

    // ---- retrieval ----

    #[test]
    fn get_task_returns_existing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let created = service.add_task("Study Rust").unwrap();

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
        service.add_task("First").unwrap();
        service.add_task("Second").unwrap();
        service.add_task("Third").unwrap();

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
        let task = service.add_task("Study Rust").unwrap();

        let completed = service.complete_task(task.id).unwrap();

        assert!(completed.completed);
        assert!(service.get_task(task.id).unwrap().completed);
    }

    #[test]
    fn complete_task_twice_is_safe_and_keeps_completion_time() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let task = service.add_task("Study Rust").unwrap();

        let first = service.complete_task(task.id).unwrap();
        let second = service.complete_task(task.id).unwrap();

        assert!(second.completed);
        assert_eq!(second.updated_at, first.updated_at);
    }

    #[test]
    fn complete_task_reports_missing_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());

        let result = service.complete_task(42);

        assert!(matches!(result, Err(TaskError::NotFound(42))));
    }

    // ---- deletion ----

    #[test]
    fn delete_task_removes_only_that_task() {
        let database = test_database();
        let service = TaskService::new(database.connection());
        let keep = service.add_task("Keep me").unwrap();
        let remove = service.add_task("Remove me").unwrap();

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
            service.add_task("Persist me").unwrap();
            service.add_task("Finish me").unwrap();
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
