use chrono::{DateTime, Local, NaiveDate, Utc};

/// A habit the user wants to do every day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Habit {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    /// Archived habits are hidden from lists and can no longer be checked in,
    /// but their history is kept.
    pub archived: bool,
    /// Unlike tasks and notes, this is parsed into a real timestamp because
    /// habit statistics need the creation *date*.
    pub created_at: DateTime<Utc>,
}

impl Habit {
    /// The local calendar day the habit was created on.
    pub fn created_on(&self) -> NaiveDate {
        self.created_at.with_timezone(&Local).date_naive()
    }
}
