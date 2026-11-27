use chrono::NaiveDate;
use rusqlite::Connection;
use thiserror::Error;

use crate::models::{Habit, HabitSummary};
use crate::repositories::HabitRepository;
use crate::services::habit_stats;

#[derive(Debug, Error)]
pub enum HabitError {
    #[error("habit name cannot be empty")]
    EmptyName,

    #[error("habit description cannot be empty (leave it out instead)")]
    EmptyDescription,

    #[error("habit {0} does not exist")]
    NotFound(i64),

    #[error(
        "habit {0} is archived, so its check-ins can't change. \
         Restore it first with: life habit unarchive {0}"
    )]
    Archived(i64),

    #[error("database operation failed")]
    Database(#[from] rusqlite::Error),
}

/// Habit business rules: validation, check-in rules, and per-habit statistics.
///
/// Methods that depend on the date take `today` as a parameter instead of
/// reading the clock, so tests can pick any date.
pub struct HabitService<'a> {
    repository: HabitRepository<'a>,
}

impl<'a> HabitService<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self {
            repository: HabitRepository::new(connection),
        }
    }

    /// Creates a habit. Surrounding whitespace is trimmed from both fields.
    pub fn add_habit(&self, name: &str, description: Option<&str>) -> Result<Habit, HabitError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(HabitError::EmptyName);
        }

        let description = description.map(str::trim);
        if description == Some("") {
            return Err(HabitError::EmptyDescription);
        }

        Ok(self.repository.create(name, description)?)
    }

    /// Returns the habits that are not archived.
    pub fn list_habits(&self) -> Result<Vec<Habit>, HabitError> {
        Ok(self.repository.list_active()?)
    }

    /// Returns any habit, including archived ones.
    pub fn get_habit(&self, id: i64) -> Result<Habit, HabitError> {
        self.repository.get(id)?.ok_or(HabitError::NotFound(id))
    }

    /// Returns the habit together with its history, streaks and completion rate.
    pub fn habit_summary(&self, id: i64, today: NaiveDate) -> Result<HabitSummary, HabitError> {
        let habit = self.get_habit(id)?;
        let dates = self.repository.checkin_dates(id)?;

        Ok(habit_stats::summarize(habit, dates, today))
    }

    /// Records that the habit was done on `today`.
    ///
    /// Returns `false` (not an error) if it was already checked in today.
    /// Archived habits cannot be checked in.
    pub fn check_in(&self, id: i64, today: NaiveDate) -> Result<bool, HabitError> {
        self.require_active(id)?;
        Ok(self.repository.check_in(id, today)?)
    }

    /// Removes the habit's check-in for `today` (the local calendar day).
    ///
    /// Returns `false` (not an error) if there was no check-in today. Only
    /// today's check-in can be removed, so earlier days are never touched.
    /// Like checking in, this is refused for archived habits.
    pub fn undo_check_in(&self, id: i64, today: NaiveDate) -> Result<bool, HabitError> {
        self.require_active(id)?;
        Ok(self.repository.delete_check_in(id, today)?)
    }

    /// Archives a habit, keeping its history. Archiving twice is harmless.
    pub fn archive_habit(&self, id: i64) -> Result<Habit, HabitError> {
        self.repository
            .set_archived(id, true)?
            .ok_or(HabitError::NotFound(id))
    }

    /// Makes an archived habit active again, with the same ID and full
    /// history. Restoring an active habit is harmless.
    pub fn unarchive_habit(&self, id: i64) -> Result<Habit, HabitError> {
        self.repository
            .set_archived(id, false)?
            .ok_or(HabitError::NotFound(id))
    }

    /// Fails unless the habit exists and is not archived.
    fn require_active(&self, id: i64) -> Result<Habit, HabitError> {
        let habit = self.get_habit(id)?;
        if habit.archived {
            return Err(HabitError::Archived(id));
        }
        Ok(habit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::database::test_support::{TempDatabaseFile, backdate_habit};
    use crate::models::Ratio;
    use crate::services::{NoteService, TaskService};
    use chrono::{Days, Local};

    fn test_database() -> Database {
        Database::in_memory().expect("in-memory database should open")
    }

    fn today() -> NaiveDate {
        Local::now().date_naive()
    }

    fn days_ago(days: u64) -> NaiveDate {
        today() - Days::new(days)
    }

    // ---- creation ----

    #[test]
    fn add_habit_creates_active_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        let habit = service
            .add_habit("  Reading  ", Some("  20 pages  "))
            .unwrap();

        assert_eq!(habit.id, 1);
        assert_eq!(habit.name, "Reading");
        assert_eq!(habit.description.as_deref(), Some("20 pages"));
        assert!(!habit.archived);
        assert_eq!(habit.created_on(), today());
    }

    #[test]
    fn add_habit_without_description_stores_none() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        let habit = service.add_habit("Exercise", None).unwrap();

        assert_eq!(habit.description, None);
    }

    #[test]
    fn add_habit_rejects_empty_or_whitespace_name() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        assert!(matches!(
            service.add_habit("", None),
            Err(HabitError::EmptyName)
        ));
        assert!(matches!(
            service.add_habit(" \t ", None),
            Err(HabitError::EmptyName)
        ));
        assert!(service.list_habits().unwrap().is_empty());
    }

    #[test]
    fn add_habit_rejects_whitespace_description() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        let result = service.add_habit("Reading", Some("   "));

        assert!(matches!(result, Err(HabitError::EmptyDescription)));
    }

    // ---- listing and viewing ----

    #[test]
    fn list_habits_returns_only_active_habits() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let reading = service.add_habit("Reading", None).unwrap();
        let old = service.add_habit("Old habit", None).unwrap();
        service.archive_habit(old.id).unwrap();

        assert_eq!(service.list_habits().unwrap(), [reading]);
    }

    #[test]
    fn get_habit_returns_existing_and_reports_missing() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let created = service.add_habit("Reading", None).unwrap();

        assert_eq!(service.get_habit(created.id).unwrap(), created);
        assert!(matches!(
            service.get_habit(42),
            Err(HabitError::NotFound(42))
        ));
    }

    // ---- check-ins ----

    #[test]
    fn check_in_records_today() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();

        assert!(service.check_in(habit.id, today()).unwrap());

        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!(summary.dates, [today()]);
        assert!(summary.done_today);
        assert_eq!(summary.current_streak, 1);
    }

    #[test]
    fn duplicate_check_in_is_not_recorded_twice() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();

        assert!(service.check_in(habit.id, today()).unwrap());
        assert!(!service.check_in(habit.id, today()).unwrap());

        let row_count: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM habit_checkins", [], |row| row.get(0))
            .unwrap();
        assert_eq!(row_count, 1);
    }

    #[test]
    fn check_in_reports_missing_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        assert!(matches!(
            service.check_in(42, today()),
            Err(HabitError::NotFound(42))
        ));
    }

    #[test]
    fn check_in_rejects_archived_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.archive_habit(habit.id).unwrap();

        let result = service.check_in(habit.id, today());

        assert!(matches!(result, Err(HabitError::Archived(id)) if id == habit.id));
    }

    // ---- archiving ----

    #[test]
    fn archive_keeps_history_and_is_repeatable() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();

        assert!(service.archive_habit(habit.id).unwrap().archived);
        assert!(service.archive_habit(habit.id).unwrap().archived);

        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert!(summary.habit.archived);
        assert_eq!(summary.dates, [today()]);
    }

    #[test]
    fn archive_reports_missing_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        assert!(matches!(
            service.archive_habit(42),
            Err(HabitError::NotFound(42))
        ));
    }

    // ---- unarchiving ----

    #[test]
    fn unarchive_restores_the_same_habit_with_its_history() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", Some("20 pages")).unwrap();
        service.check_in(habit.id, days_ago(1)).unwrap();
        service.check_in(habit.id, today()).unwrap();
        service.archive_habit(habit.id).unwrap();
        assert!(service.list_habits().unwrap().is_empty());

        let restored = service.unarchive_habit(habit.id).unwrap();

        // Same habit, not a new one: only the archived flag changed.
        assert_eq!(restored, habit);
        assert_eq!(service.list_habits().unwrap(), [restored]);
        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!(summary.dates, [days_ago(1), today()]);
        assert_eq!(summary.current_streak, 2);
        // Check-ins work again once restored.
        assert!(!service.check_in(habit.id, today()).unwrap());
    }

    #[test]
    fn unarchive_of_active_habit_changes_nothing() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();

        assert_eq!(service.unarchive_habit(habit.id).unwrap(), habit);
        assert_eq!(service.list_habits().unwrap(), [habit]);
    }

    #[test]
    fn unarchive_reports_missing_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());

        assert!(matches!(
            service.unarchive_habit(42),
            Err(HabitError::NotFound(42))
        ));
    }

    // ---- undoing a check-in ----

    #[test]
    fn undo_removes_only_todays_check_in_for_that_habit() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let reading = service.add_habit("Reading", None).unwrap();
        let exercise = service.add_habit("Exercise", None).unwrap();
        for day in [days_ago(2), days_ago(1), today()] {
            service.check_in(reading.id, day).unwrap();
        }
        service.check_in(exercise.id, today()).unwrap();

        assert!(service.undo_check_in(reading.id, today()).unwrap());

        let reading_dates = service.habit_summary(reading.id, today()).unwrap().dates;
        let exercise_dates = service.habit_summary(exercise.id, today()).unwrap().dates;
        assert_eq!(reading_dates, [days_ago(2), days_ago(1)]);
        assert_eq!(exercise_dates, [today()]);
    }

    #[test]
    fn undo_without_a_check_in_today_changes_nothing() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, days_ago(1)).unwrap();

        assert!(!service.undo_check_in(habit.id, today()).unwrap());

        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!(summary.dates, [days_ago(1)]);
    }

    #[test]
    fn undoing_the_same_check_in_twice_is_harmless() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();

        assert!(service.undo_check_in(habit.id, today()).unwrap());
        assert!(!service.undo_check_in(habit.id, today()).unwrap());
        assert!(
            service
                .habit_summary(habit.id, today())
                .unwrap()
                .dates
                .is_empty()
        );
    }

    #[test]
    fn streaks_are_recalculated_after_undo() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        for day in [days_ago(2), days_ago(1), today()] {
            service.check_in(habit.id, day).unwrap();
        }
        let before = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!((before.current_streak, before.longest_streak), (3, 3));

        service.undo_check_in(habit.id, today()).unwrap();

        // Yesterday still counts: today isn't over, so the streak is 2, not 0.
        let after = service.habit_summary(habit.id, today()).unwrap();
        assert!(!after.done_today);
        assert_eq!((after.current_streak, after.longest_streak), (2, 2));
    }

    #[test]
    fn undoing_the_only_check_in_leaves_no_streak() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();

        service.undo_check_in(habit.id, today()).unwrap();

        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!((summary.current_streak, summary.longest_streak), (0, 0));
    }

    #[test]
    fn duplicate_protection_still_works_after_undo() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();
        service.undo_check_in(habit.id, today()).unwrap();

        assert!(service.check_in(habit.id, today()).unwrap());
        assert!(!service.check_in(habit.id, today()).unwrap());

        let row_count: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM habit_checkins", [], |row| row.get(0))
            .unwrap();
        assert_eq!(row_count, 1);
    }

    #[test]
    fn undo_reports_missing_and_archived_habits() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();
        service.archive_habit(habit.id).unwrap();

        assert!(matches!(
            service.undo_check_in(42, today()),
            Err(HabitError::NotFound(42))
        ));
        assert!(matches!(
            service.undo_check_in(habit.id, today()),
            Err(HabitError::Archived(_))
        ));
        // The archived habit's history was left alone.
        let summary = service.habit_summary(habit.id, today()).unwrap();
        assert_eq!(summary.dates, [today()]);
    }

    // ---- history and statistics ----

    #[test]
    fn history_is_in_chronological_order_whatever_the_check_in_order() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        for day in [today(), days_ago(5), days_ago(2), days_ago(3)] {
            service.check_in(habit.id, day).unwrap();
        }

        let summary = service.habit_summary(habit.id, today()).unwrap();

        assert_eq!(
            summary.dates,
            [days_ago(5), days_ago(3), days_ago(2), today()]
        );
        assert_eq!(summary.current_streak, 1);
        assert_eq!(summary.longest_streak, 2);
    }

    #[test]
    fn history_of_a_habit_with_one_check_in() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        service.check_in(habit.id, today()).unwrap();

        let summary = service.habit_summary(habit.id, today()).unwrap();

        assert_eq!(summary.dates, [today()]);
        assert_eq!((summary.current_streak, summary.longest_streak), (1, 1));
    }

    #[test]
    fn summary_reports_history_streaks_and_completion() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();
        backdate_habit(&database, habit.id, 9); // 10 days including today

        // Done 9, 8, 7, 6 days ago (4 in a row), then yesterday; not yet today.
        for days in [9, 8, 7, 6, 1] {
            service.check_in(habit.id, days_ago(days)).unwrap();
        }

        let summary = service.habit_summary(habit.id, today()).unwrap();

        assert_eq!(summary.dates.len(), 5);
        assert_eq!(summary.dates.first(), Some(&days_ago(9)));
        assert!(!summary.done_today);
        assert_eq!(summary.current_streak, 1); // yesterday still counts
        assert_eq!(summary.longest_streak, 4);
        assert_eq!(summary.completion, Ratio { done: 5, total: 10 });
        assert_eq!(summary.completion.percent(), Some(50));
    }

    #[test]
    fn summary_of_new_habit_has_no_streak_and_counts_only_today() {
        let database = test_database();
        let service = HabitService::new(database.connection());
        let habit = service.add_habit("Reading", None).unwrap();

        let summary = service.habit_summary(habit.id, today()).unwrap();

        assert!(summary.dates.is_empty());
        assert_eq!(summary.current_streak, 0);
        assert_eq!(summary.longest_streak, 0);
        assert_eq!(summary.completion, Ratio { done: 0, total: 1 });
    }

    // ---- integrity and independence ----

    #[test]
    fn database_rejects_check_in_for_unknown_habit() {
        let database = test_database();
        let repository = HabitRepository::new(database.connection());

        // Bypasses the service on purpose: the foreign key must stop this.
        let result = repository.check_in(999, today());

        assert!(result.is_err());
    }

    #[test]
    fn habit_operations_do_not_affect_tasks_or_notes() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        let notes = NoteService::new(database.connection());
        let habits = HabitService::new(database.connection());
        tasks.add_task("Study Rust", None).unwrap();
        tasks.complete_task(1).unwrap();
        notes.add_note("A note", None).unwrap();
        let tasks_before = tasks.list_tasks().unwrap();
        let notes_before = notes.list_notes().unwrap();

        let habit = habits.add_habit("Reading", None).unwrap();
        habits.check_in(habit.id, today()).unwrap();
        habits.archive_habit(habit.id).unwrap();

        assert_eq!(tasks.list_tasks().unwrap(), tasks_before);
        assert_eq!(notes.list_notes().unwrap(), notes_before);
    }

    #[test]
    fn habits_and_check_ins_survive_reopening_the_database() {
        let temp_file = TempDatabaseFile::new("habit-persistence");

        {
            let database = Database::open(temp_file.path()).unwrap();
            let service = HabitService::new(database.connection());
            let habit = service.add_habit("Reading", None).unwrap();
            service.check_in(habit.id, days_ago(1)).unwrap();
            service.check_in(habit.id, today()).unwrap();
        }

        let database = Database::open(temp_file.path()).unwrap();
        let service = HabitService::new(database.connection());
        let summary = service.habit_summary(1, today()).unwrap();

        assert_eq!(summary.habit.name, "Reading");
        assert_eq!(summary.current_streak, 2);
    }
}
