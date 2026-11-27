/// A single to-do item stored in the `tasks` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: i64,
    pub title: String,
    pub completed: bool,
    /// UTC timestamp in ISO 8601 format, set by SQLite on insert.
    pub created_at: String,
    /// UTC timestamp in ISO 8601 format, refreshed whenever the task changes.
    pub updated_at: String,
}
