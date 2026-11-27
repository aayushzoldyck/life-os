use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::models::Habit;

/// Runs SQL queries against the `habits` and `habit_checkins` tables.
///
/// Like the other repositories, it only talks to the database; validation
/// and statistics live in `HabitService` and `habit_stats`.
pub struct HabitRepository<'a> {
    connection: &'a Connection,
}

impl<'a> HabitRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// Inserts a new habit and returns it, including the generated ID and timestamp.
    pub fn create(&self, name: &str, description: Option<&str>) -> rusqlite::Result<Habit> {
        self.connection.query_row(
            "INSERT INTO habits (name, description) VALUES (?1, ?2)
             RETURNING id, name, description, archived, created_at",
            params![name, description],
            habit_from_row,
        )
    }

    /// Returns all habits that are not archived, oldest first.
    pub fn list_active(&self) -> rusqlite::Result<Vec<Habit>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, description, archived, created_at
             FROM habits
             WHERE archived = 0
             ORDER BY id",
        )?;

        let habits = statement.query_map([], habit_from_row)?;
        habits.collect()
    }

    /// Returns the habit with the given ID (archived or not), or `None`.
    pub fn get(&self, id: i64) -> rusqlite::Result<Option<Habit>> {
        self.connection
            .query_row(
                "SELECT id, name, description, archived, created_at
                 FROM habits
                 WHERE id = ?1",
                params![id],
                habit_from_row,
            )
            .optional()
    }

    /// Archives (`true`) or restores (`false`) the habit and returns it, or
    /// `None` if it does not exist. Setting the state it already has changes
    /// nothing. Only the `archived` flag changes: the ID, name, creation time
    /// and check-ins are untouched.
    pub fn set_archived(&self, id: i64, archived: bool) -> rusqlite::Result<Option<Habit>> {
        self.connection
            .query_row(
                "UPDATE habits
                 SET archived = ?2
                 WHERE id = ?1
                 RETURNING id, name, description, archived, created_at",
                params![id, archived],
                habit_from_row,
            )
            .optional()
    }

    /// Records that the habit was done on `date`.
    ///
    /// Returns `false` if it was already recorded for that day. The
    /// `UNIQUE (habit_id, completed_on)` constraint decides this inside
    /// SQLite, so two check-ins at the same moment still produce one row.
    pub fn check_in(&self, habit_id: i64, date: NaiveDate) -> rusqlite::Result<bool> {
        let inserted_rows = self.connection.execute(
            "INSERT INTO habit_checkins (habit_id, completed_on) VALUES (?1, ?2)
             ON CONFLICT (habit_id, completed_on) DO NOTHING",
            params![habit_id, date],
        )?;

        Ok(inserted_rows > 0)
    }

    /// Deletes the habit's check-in for exactly `date`, if there is one.
    /// Returns `false` if there was nothing to delete. Both the habit and the
    /// date must match, so other days and other habits are never touched.
    pub fn delete_check_in(&self, habit_id: i64, date: NaiveDate) -> rusqlite::Result<bool> {
        let deleted_rows = self.connection.execute(
            "DELETE FROM habit_checkins
             WHERE habit_id = ?1 AND completed_on = ?2",
            params![habit_id, date],
        )?;

        Ok(deleted_rows > 0)
    }

    /// All dates the habit was checked in, oldest first.
    pub fn checkin_dates(&self, habit_id: i64) -> rusqlite::Result<Vec<NaiveDate>> {
        let mut statement = self.connection.prepare(
            "SELECT completed_on
             FROM habit_checkins
             WHERE habit_id = ?1
             ORDER BY completed_on",
        )?;

        let dates = statement.query_map(params![habit_id], |row| row.get("completed_on"))?;
        dates.collect()
    }

    /// Every check-in of every active habit as `(habit_id, date)`, ordered by
    /// habit and then date. Lets reports load all history in one query.
    pub fn active_checkins(&self) -> rusqlite::Result<Vec<(i64, NaiveDate)>> {
        let mut statement = self.connection.prepare(
            "SELECT checkin.habit_id, checkin.completed_on
             FROM habit_checkins AS checkin
             JOIN habits AS habit ON habit.id = checkin.habit_id
             WHERE habit.archived = 0
             ORDER BY checkin.habit_id, checkin.completed_on",
        )?;

        let checkins = statement.query_map([], |row| {
            Ok((row.get("habit_id")?, row.get("completed_on")?))
        })?;
        checkins.collect()
    }

    /// IDs of the habits checked in on `date`.
    pub fn habit_ids_checked_in_on(&self, date: NaiveDate) -> rusqlite::Result<Vec<i64>> {
        let mut statement = self.connection.prepare(
            "SELECT habit_id
             FROM habit_checkins
             WHERE completed_on = ?1",
        )?;

        let ids = statement.query_map(params![date], |row| row.get("habit_id"))?;
        ids.collect()
    }
}

/// Converts one database row into a `Habit`.
fn habit_from_row(row: &Row) -> rusqlite::Result<Habit> {
    Ok(Habit {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        archived: row.get("archived")?,
        created_at: row.get("created_at")?,
    })
}
