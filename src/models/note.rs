/// A free-form note stored in the `notes` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub content: String,
    /// UTC timestamp in ISO 8601 format, set by SQLite on insert.
    pub created_at: String,
    /// UTC timestamp in ISO 8601 format, refreshed whenever the note is edited.
    pub updated_at: String,
}
