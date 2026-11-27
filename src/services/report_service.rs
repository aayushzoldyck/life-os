//! Read-only summaries across tasks and habits: the daily dashboard and
//! the statistics reports. Nothing here changes the database.

use std::collections::HashMap;

use chrono::{Datelike, Days, Months, NaiveDate};
use rusqlite::Connection;

use crate::models::{
    DailyDashboard, HabitPeriodResult, HabitStatus, HabitSummary, PeriodReport, Ratio,
    TaskActivity, TaskCounts,
};
use crate::repositories::{HabitRepository, TaskRepository};
use crate::services::habit_stats;

/// Builds dashboards and reports. Like `HabitService`, it takes `today` as
/// a parameter so tests control the date.
///
/// It only reads data, so database errors are its only failure mode and it
/// returns them directly instead of defining its own error type.
pub struct ReportService<'a> {
    tasks: TaskRepository<'a>,
    habits: HabitRepository<'a>,
}

impl<'a> ReportService<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self {
            tasks: TaskRepository::new(connection),
            habits: HabitRepository::new(connection),
        }
    }

    /// Data for `life today`: five small queries, whatever the history size.
    pub fn daily_dashboard(&self, today: NaiveDate) -> rusqlite::Result<DailyDashboard> {
        let tasks = self.tasks.counts()?;
        let tasks_today = self.tasks.activity_between(today, today)?;
        let (tasks_due_today, tasks_overdue) = self.tasks.due_counts(today)?;
        let done_today = self.habits.habit_ids_checked_in_on(today)?;

        let habits = self
            .habits
            .list_active()?
            .into_iter()
            .map(|habit| HabitStatus {
                done_today: done_today.contains(&habit.id),
                name: habit.name,
            })
            .collect();

        Ok(DailyDashboard {
            date: today,
            tasks,
            tasks_today,
            tasks_due_today,
            tasks_overdue,
            habits,
        })
    }

    /// Total and completed counts for all tasks.
    pub fn task_counts(&self) -> rusqlite::Result<TaskCounts> {
        self.tasks.counts()
    }

    /// Tasks created and tasks completed between `start` and `end` (inclusive).
    pub fn task_activity_between(
        &self,
        start: NaiveDate,
        end: NaiveDate,
    ) -> rusqlite::Result<TaskActivity> {
        self.tasks.activity_between(start, end)
    }

    /// Streaks and completion for every active habit, using two queries
    /// in total no matter how many habits there are.
    pub fn habit_summaries(&self, today: NaiveDate) -> rusqlite::Result<Vec<HabitSummary>> {
        let habits = self.habits.list_active()?;

        let mut dates_by_habit: HashMap<i64, Vec<NaiveDate>> = HashMap::new();
        for (habit_id, date) in self.habits.active_checkins()? {
            // Rows arrive sorted by date, so each list stays oldest first.
            dates_by_habit.entry(habit_id).or_default().push(date);
        }

        let summaries = habits
            .into_iter()
            .map(|habit| {
                let dates = dates_by_habit.remove(&habit.id).unwrap_or_default();
                habit_stats::summarize(habit, dates, today)
            })
            .collect();
        Ok(summaries)
    }

    /// A report for the calendar period `start..=end`.
    ///
    /// For habits, only days that could actually have been checked in are
    /// counted: not before the habit was created, and not after today.
    pub fn period_report(
        &self,
        start: NaiveDate,
        end: NaiveDate,
        today: NaiveDate,
    ) -> rusqlite::Result<PeriodReport> {
        let tasks = self.tasks.activity_between(start, end)?;
        let tasks_pending_now = self.tasks.counts()?.pending();

        let habits = self
            .habit_summaries(today)?
            .into_iter()
            .map(|summary| {
                let first_day = start.max(summary.habit.created_on());
                let last_day = end.min(today);
                HabitPeriodResult {
                    completion: habit_stats::completion_between(
                        &summary.dates,
                        first_day,
                        last_day,
                    ),
                    name: summary.habit.name,
                }
            })
            .collect();

        Ok(PeriodReport {
            start,
            end,
            today,
            tasks,
            tasks_pending_now,
            habits,
        })
    }
}

/// The calendar week containing `day`, Monday to Sunday.
pub fn week_range(day: NaiveDate) -> (NaiveDate, NaiveDate) {
    let days_since_monday = u64::from(day.weekday().num_days_from_monday());
    let monday = day - Days::new(days_since_monday);
    (monday, monday + Days::new(6))
}

/// The calendar month containing `day`, from the 1st to its last day.
pub fn month_range(day: NaiveDate) -> (NaiveDate, NaiveDate) {
    // `day0()` is the zero-based day of the month (0 on the 1st).
    let first = day - Days::new(u64::from(day.day0()));
    // chrono knows each month's length, including leap-year Februaries.
    let last = first + Months::new(1) - Days::new(1);
    (first, last)
}

/// All habits' completion combined into one rate.
pub fn combined_completion(summaries: &[HabitSummary]) -> Ratio {
    summaries.iter().fold(Ratio::default(), |sum, summary| {
        sum.plus(summary.completion)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::database::test_support::{backdate_habit, set_task_times};
    use crate::services::{HabitService, TaskService};
    use chrono::{Local, NaiveDateTime};

    fn test_database() -> Database {
        Database::in_memory().expect("in-memory database should open")
    }

    fn today() -> NaiveDate {
        Local::now().date_naive()
    }

    fn days_ago(days: u64) -> NaiveDate {
        today() - Days::new(days)
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("test dates are valid")
    }

    // ---- calendar ranges ----

    #[test]
    fn week_range_runs_monday_to_sunday() {
        let week = (date("2026-11-23"), date("2026-11-29"));

        assert_eq!(week_range(date("2026-11-23")), week); // Monday
        assert_eq!(week_range(date("2026-11-27")), week); // Friday
        assert_eq!(week_range(date("2026-11-29")), week); // Sunday
    }

    #[test]
    fn week_range_crosses_month_and_year_boundaries() {
        // Thursday 2026-12-31 is in the week Mon 2026-12-28 .. Sun 2027-01-03.
        assert_eq!(
            week_range(date("2026-12-31")),
            (date("2026-12-28"), date("2027-01-03"))
        );
        assert_eq!(
            week_range(date("2026-05-01")),
            (date("2026-04-27"), date("2026-05-03"))
        );
    }

    #[test]
    fn month_range_knows_month_lengths() {
        assert_eq!(
            month_range(date("2026-11-27")),
            (date("2026-11-01"), date("2026-11-30"))
        );
        assert_eq!(
            month_range(date("2026-12-31")),
            (date("2026-12-01"), date("2026-12-31"))
        );
        assert_eq!(
            month_range(date("2026-01-01")),
            (date("2026-01-01"), date("2026-01-31"))
        );
    }

    #[test]
    fn month_range_handles_february_in_leap_and_normal_years() {
        assert_eq!(
            month_range(date("2028-02-10")),
            (date("2028-02-01"), date("2028-02-29"))
        );
        assert_eq!(
            month_range(date("2027-02-10")),
            (date("2027-02-01"), date("2027-02-28"))
        );
    }

    // ---- statistics ----

    #[test]
    fn statistics_of_empty_database_have_no_data() {
        let database = test_database();
        let reports = ReportService::new(database.connection());
        let (start, end) = week_range(today());

        let summaries = reports.habit_summaries(today()).unwrap();
        let report = reports.period_report(start, end, today()).unwrap();

        assert_eq!(reports.task_counts().unwrap(), TaskCounts::default());
        assert!(summaries.is_empty());
        assert_eq!(combined_completion(&summaries).percent(), None);
        assert_eq!(report.tasks, TaskActivity::default());
        assert_eq!(report.tasks_pending_now, 0);
        assert!(report.habits.is_empty());
        assert_eq!(report.habit_completion().percent(), None);
    }

    #[test]
    fn task_statistics_count_all_and_activity_in_period() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        tasks.add_task("A", None).unwrap();
        tasks.add_task("B", None).unwrap();
        tasks.add_task("C", None).unwrap();
        tasks.complete_task(2).unwrap();
        let reports = ReportService::new(database.connection());

        let all = reports.task_counts().unwrap();
        let activity_today = reports.task_activity_between(today(), today()).unwrap();
        let activity_yesterday = reports
            .task_activity_between(days_ago(1), days_ago(1))
            .unwrap();

        assert_eq!(
            all,
            TaskCounts {
                total: 3,
                completed: 1
            }
        );
        assert_eq!(all.completion().percent(), Some(33));
        assert_eq!(
            activity_today,
            TaskActivity {
                created: 3,
                completed: 1
            }
        );
        assert_eq!(activity_yesterday, TaskActivity::default());
    }

    #[test]
    fn habit_statistics_cover_each_active_habit() {
        let database = test_database();
        let habits = HabitService::new(database.connection());
        let reading = habits.add_habit("Reading", None).unwrap();
        let exercise = habits.add_habit("Exercise", None).unwrap();
        let archived = habits.add_habit("Old", None).unwrap();
        backdate_habit(&database, reading.id, 4); // 5 days including today
        for days in [4, 3, 1, 0] {
            habits.check_in(reading.id, days_ago(days)).unwrap();
        }
        habits.check_in(archived.id, today()).unwrap();
        habits.archive_habit(archived.id).unwrap();

        let summaries = ReportService::new(database.connection())
            .habit_summaries(today())
            .unwrap();

        assert_eq!(summaries.len(), 2);
        let reading_stats = &summaries[0];
        assert_eq!(reading_stats.habit.id, reading.id);
        assert_eq!(reading_stats.dates.len(), 4);
        assert_eq!(reading_stats.current_streak, 2);
        assert_eq!(reading_stats.longest_streak, 2);
        assert_eq!(reading_stats.completion, Ratio { done: 4, total: 5 });
        let exercise_stats = &summaries[1];
        assert_eq!(exercise_stats.habit.id, exercise.id);
        assert_eq!(exercise_stats.completion, Ratio { done: 0, total: 1 });
        // Archived habits' check-ins are left out of the totals.
        assert_eq!(combined_completion(&summaries), Ratio { done: 4, total: 6 });
    }

    // ---- weekly and monthly reports ----

    #[test]
    fn period_report_counts_only_days_that_could_be_checked_in() {
        let database = test_database();
        let habits = HabitService::new(database.connection());
        let tasks = TaskService::new(database.connection());
        tasks.add_task("New task", None).unwrap();
        let reading = habits.add_habit("Reading", None).unwrap();
        let exercise = habits.add_habit("Exercise", None).unwrap();
        backdate_habit(&database, reading.id, 10); // existed all period
        backdate_habit(&database, exercise.id, 2); // created mid-period
        habits.check_in(reading.id, days_ago(8)).unwrap(); // before period
        for days in [6, 5, 0] {
            habits.check_in(reading.id, days_ago(days)).unwrap();
        }
        habits.check_in(exercise.id, today()).unwrap();

        // A 10-day period: 7 days up to today plus 3 future days.
        let start = days_ago(6);
        let end = today() + Days::new(3);
        let report = ReportService::new(database.connection())
            .period_report(start, end, today())
            .unwrap();

        assert_eq!((report.start, report.end), (start, end));
        assert_eq!(
            report.tasks,
            TaskActivity {
                created: 1,
                completed: 0
            }
        );
        assert_eq!(report.tasks_pending_now, 1);
        assert_eq!(report.habits[0].name, "Reading");
        assert_eq!(report.habits[0].completion, Ratio { done: 3, total: 7 });
        assert_eq!(report.habits[1].name, "Exercise");
        assert_eq!(report.habits[1].completion, Ratio { done: 1, total: 3 });
        assert_eq!(report.habit_completion(), Ratio { done: 4, total: 10 });
        assert_eq!(report.habit_completion().percent(), Some(40));
    }

    #[test]
    fn weekly_and_monthly_reports_use_calendar_ranges() {
        let database = test_database();
        let habits = HabitService::new(database.connection());
        let reading = habits.add_habit("Reading", None).unwrap();
        habits.check_in(reading.id, today()).unwrap();
        let reports = ReportService::new(database.connection());

        let (week_start, week_end) = week_range(today());
        let (month_start, month_end) = month_range(today());
        let weekly = reports
            .period_report(week_start, week_end, today())
            .unwrap();
        let monthly = reports
            .period_report(month_start, month_end, today())
            .unwrap();

        // Created today, so only today counts in either period.
        assert_eq!(weekly.habit_completion(), Ratio { done: 1, total: 1 });
        assert_eq!(monthly.habit_completion(), Ratio { done: 1, total: 1 });
        assert!(week_start <= today() && today() <= week_end);
        assert!(month_start <= today() && today() <= month_end);
    }

    // ---- task completion dates in reports ----

    /// A local date-time, e.g. `local("2026-11-29 23:30")`.
    fn local(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("test times are valid")
    }

    fn activity(created: usize, completed: usize) -> TaskActivity {
        TaskActivity { created, completed }
    }

    /// Five tasks around the week of Mon 2026-11-23 .. Sun 2026-11-29 and the
    /// end of November, with times close to local midnight.
    fn tasks_around_month_end(database: &Database) {
        let tasks = TaskService::new(database.connection());
        for title in ["Old", "Pending", "Late Sunday", "Month end", "Undone"] {
            tasks.add_task(title, None).unwrap();
        }
        // 1: created in October, completed mid-week.
        set_task_times(
            database,
            1,
            local("2026-10-15 12:00"),
            Some(local("2026-11-25 12:00")),
        );
        // 2: created mid-week, still pending.
        set_task_times(database, 2, local("2026-11-24 09:00"), None);
        // 3: created late Sunday, completed just after midnight on Monday.
        set_task_times(
            database,
            3,
            local("2026-11-29 23:30"),
            Some(local("2026-11-30 00:30")),
        );
        // 4: created on the last evening of November, completed on 1 December.
        set_task_times(
            database,
            4,
            local("2026-11-30 23:00"),
            Some(local("2026-12-01 00:15")),
        );
        // 5: completed mid-week, then undone.
        set_task_times(
            database,
            5,
            local("2026-11-25 10:00"),
            Some(local("2026-11-26 10:00")),
        );
        tasks.undo_task(5).unwrap();
    }

    #[test]
    fn weekly_task_activity_uses_completion_dates_not_creation_dates() {
        let database = test_database();
        tasks_around_month_end(&database);
        let reports = ReportService::new(database.connection());

        let (start, end) = week_range(date("2026-11-27"));
        let this_week = reports.task_activity_between(start, end).unwrap();

        // Created: Pending, Late Sunday, Undone. Completed: only Old, which
        // was created in October; Late Sunday finished on Monday (next week),
        // and Undone no longer counts.
        assert_eq!((start, end), (date("2026-11-23"), date("2026-11-29")));
        assert_eq!(this_week, activity(3, 1));
    }

    #[test]
    fn each_completion_is_counted_in_exactly_one_week() {
        let database = test_database();
        tasks_around_month_end(&database);
        let reports = ReportService::new(database.connection());

        let weeks = [date("2026-11-20"), date("2026-11-27"), date("2026-12-02")];
        let completed: Vec<usize> = weeks
            .iter()
            .map(|day| {
                let (start, end) = week_range(*day);
                reports.task_activity_between(start, end).unwrap().completed
            })
            .collect();

        // Week of 16th: none. Week of 23rd: Old. Week of 30th: Late Sunday and
        // Month end. Total 3 = the three tasks that are completed now.
        assert_eq!(completed, [0, 1, 2]);
        assert_eq!(reports.task_counts().unwrap().completed, 3);
    }

    #[test]
    fn monthly_task_activity_respects_month_boundaries() {
        let database = test_database();
        tasks_around_month_end(&database);
        let reports = ReportService::new(database.connection());

        let activity_in = |day: &str| {
            let (start, end) = month_range(date(day));
            reports.task_activity_between(start, end).unwrap()
        };

        // October: Old was created. November: four created; completed are Old
        // (25th) and Late Sunday (30th, 00:30). December: Month end completed.
        assert_eq!(activity_in("2026-10-10"), activity(1, 0));
        assert_eq!(activity_in("2026-11-10"), activity(4, 2));
        assert_eq!(activity_in("2026-12-10"), activity(0, 1));
    }

    #[test]
    fn empty_period_has_no_task_activity() {
        let database = test_database();
        tasks_around_month_end(&database);
        let reports = ReportService::new(database.connection());

        let (start, end) = week_range(date("2026-06-10"));
        let report = reports
            .period_report(start, end, date("2026-06-10"))
            .unwrap();

        assert_eq!(report.tasks, TaskActivity::default());
        // Pending right now: Pending and Undone, regardless of the period.
        assert_eq!(report.tasks_pending_now, 2);
    }

    // ---- daily dashboard ----

    #[test]
    fn dashboard_separates_created_today_from_completed_today() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        let now = Local::now().naive_local();
        let three_days_ago = now - chrono::Duration::days(3);
        let two_days_ago = now - chrono::Duration::days(2);
        for title in [
            "Created today",
            "Done today",
            "Done earlier",
            "Old, done today",
        ] {
            tasks.add_task(title, None).unwrap();
        }
        // 1: created today, still pending (left as added).
        // 2: created and completed today.
        tasks.complete_task(2).unwrap();
        // 3: created and completed on earlier days.
        set_task_times(&database, 3, three_days_ago, Some(two_days_ago));
        // 4: created three days ago, completed today.
        set_task_times(&database, 4, three_days_ago, None);
        tasks.complete_task(4).unwrap();

        let dashboard = ReportService::new(database.connection())
            .daily_dashboard(today())
            .unwrap();

        assert_eq!(
            dashboard.tasks,
            TaskCounts {
                total: 4,
                completed: 3
            }
        );
        assert_eq!(dashboard.tasks.pending(), 1);
        assert_eq!(dashboard.tasks_today, activity(2, 2));
    }

    #[test]
    fn dashboard_does_not_count_a_completion_that_was_undone() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        tasks.add_task("Changed my mind", None).unwrap();
        tasks.complete_task(1).unwrap();
        tasks.undo_task(1).unwrap();

        let dashboard = ReportService::new(database.connection())
            .daily_dashboard(today())
            .unwrap();

        assert_eq!(dashboard.tasks.completed, 0);
        assert_eq!(dashboard.tasks_today, activity(1, 0));
    }

    #[test]
    fn dashboard_counts_pending_tasks_due_today_and_overdue() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        let day = |offset: i64| today().checked_add_signed(chrono::Duration::days(offset));
        tasks.add_task("Due today", day(0)).unwrap();
        tasks.add_task("Due today, done", day(0)).unwrap();
        tasks.add_task("Overdue", day(-3)).unwrap();
        tasks.add_task("Overdue, done", day(-1)).unwrap();
        tasks.add_task("Later", day(2)).unwrap();
        tasks.add_task("Undated", None).unwrap();
        tasks.complete_task(2).unwrap();
        tasks.complete_task(4).unwrap();

        let dashboard = ReportService::new(database.connection())
            .daily_dashboard(today())
            .unwrap();

        assert_eq!(dashboard.tasks_due_today, 1);
        assert_eq!(dashboard.tasks_overdue, 1);
    }

    #[test]
    fn dashboard_of_empty_database_has_no_data() {
        let database = test_database();
        let reports = ReportService::new(database.connection());

        let dashboard = reports.daily_dashboard(today()).unwrap();

        assert_eq!(dashboard.date, today());
        assert_eq!(dashboard.tasks, TaskCounts::default());
        assert_eq!(dashboard.tasks_today, TaskActivity::default());
        assert!(dashboard.habits.is_empty());
        assert_eq!(dashboard.tasks.completion().percent(), None);
        assert_eq!(dashboard.habits_done().percent(), None);
    }

    #[test]
    fn dashboard_counts_tasks_with_mixed_completion() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        for title in ["A", "B", "C", "D", "E"] {
            tasks.add_task(title, None).unwrap();
        }
        tasks.complete_task(1).unwrap();
        tasks.complete_task(4).unwrap();

        let dashboard = ReportService::new(database.connection())
            .daily_dashboard(today())
            .unwrap();

        assert_eq!(dashboard.tasks.total, 5);
        assert_eq!(dashboard.tasks.completed, 2);
        assert_eq!(dashboard.tasks.pending(), 3);
        assert_eq!(dashboard.tasks.completion(), Ratio { done: 2, total: 5 });
    }

    #[test]
    fn dashboard_shows_which_active_habits_are_done_today() {
        let database = test_database();
        let habits = HabitService::new(database.connection());
        let reading = habits.add_habit("Reading", None).unwrap();
        habits.add_habit("Exercise", None).unwrap();
        let learning = habits.add_habit("Learning", None).unwrap();
        let archived = habits.add_habit("Old", None).unwrap();
        habits.check_in(reading.id, today()).unwrap();
        habits.check_in(learning.id, today()).unwrap();
        habits.check_in(archived.id, today()).unwrap();
        habits.archive_habit(archived.id).unwrap();
        // Yesterday's check-in must not count as today's.
        let yesterday = today() - Days::new(1);
        habits.check_in(2, yesterday).unwrap();

        let dashboard = ReportService::new(database.connection())
            .daily_dashboard(today())
            .unwrap();

        let status: Vec<(&str, bool)> = dashboard
            .habits
            .iter()
            .map(|habit| (habit.name.as_str(), habit.done_today))
            .collect();
        assert_eq!(
            status,
            [("Reading", true), ("Exercise", false), ("Learning", true)]
        );
        assert_eq!(dashboard.habits_done(), Ratio { done: 2, total: 3 });
        assert_eq!(dashboard.habits_done().percent(), Some(67));
    }
}
