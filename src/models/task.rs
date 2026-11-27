use chrono::{DateTime, NaiveDate, Utc};

/// A single to-do item stored in the `tasks` table.
///
/// Timestamps are stored and held in UTC; commands convert them to local
/// time only when displaying them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: i64,
    pub title: String,
    pub completed: bool,
    /// When the task was completed; `None` while it is pending.
    pub completed_at: Option<DateTime<Utc>>,
    /// The local calendar day the task should be done by, if any. A plain
    /// date, not a timestamp, so it never shifts with the time zone.
    pub due_date: Option<NaiveDate>,
    /// Set by SQLite when the task is created.
    pub created_at: DateTime<Utc>,
    /// Refreshed whenever the task changes (edit, done, undo).
    pub updated_at: DateTime<Utc>,
}

impl Task {
    /// Pending with a due date before `today`. Completed tasks are never overdue.
    pub fn is_overdue(&self, today: NaiveDate) -> bool {
        !self.completed && self.due_date.is_some_and(|due| due < today)
    }
}

/// Which tasks `task list` shows. The dated filters carry the local "today".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskFilter {
    All,
    Pending,
    Completed,
    /// Pending tasks due before the given day.
    Overdue(NaiveDate),
    /// Pending tasks due on the given day.
    DueOn(NaiveDate),
}

/// The order `task list` uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskSort {
    /// Creation order.
    Id,
    /// Earliest due date first; tasks without one last.
    DueDate,
}
