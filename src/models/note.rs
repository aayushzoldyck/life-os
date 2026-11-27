use chrono::{DateTime, Utc};

/// A free-form note stored in the `notes` table.
///
/// Timestamps are stored and held in UTC; commands convert them to local
/// time only when displaying them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub content: String,
    /// Set by SQLite when the note is created.
    pub created_at: DateTime<Utc>,
    /// Refreshed whenever the note is edited.
    pub updated_at: DateTime<Utc>,
}
