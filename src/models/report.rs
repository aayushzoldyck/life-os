//! Read-only summaries used by the dashboard and statistics commands.

use std::fmt;

use chrono::NaiveDate;

use super::Habit;

/// "`done` out of `total`", e.g. 3 of 7 days. Used for every percentage so
/// that an empty total is shown as "no data" instead of a misleading 0%.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ratio {
    pub done: usize,
    pub total: usize,
}

impl Ratio {
    /// The percentage rounded to the nearest whole number,
    /// or `None` when there is nothing to measure.
    pub fn percent(&self) -> Option<usize> {
        if self.total == 0 {
            return None;
        }
        // Integer rounding: adding half the divisor rounds to nearest.
        Some((self.done * 100 + self.total / 2) / self.total)
    }

    /// Adds two ratios, e.g. to combine several habits into one rate.
    pub fn plus(self, other: Ratio) -> Ratio {
        Ratio {
            done: self.done + other.done,
            total: self.total + other.total,
        }
    }
}

impl fmt::Display for Ratio {
    /// Formats as `3/7 (43%)`, or `0/0 (no data)`.
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self.percent() {
            Some(percent) => write!(formatter, "{}/{} ({percent}%)", self.done, self.total),
            None => write!(formatter, "{}/{} (no data)", self.done, self.total),
        }
    }
}

/// How many tasks exist and how many of them are completed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskCounts {
    pub total: usize,
    pub completed: usize,
}

impl TaskCounts {
    pub fn pending(&self) -> usize {
        self.total - self.completed
    }

    pub fn completion(&self) -> Ratio {
        Ratio {
            done: self.completed,
            total: self.total,
        }
    }
}

/// What happened to tasks during a range of days. A task created in one
/// period and completed in another counts in each period for that event.
///
/// Deliberately has no percentage: "completed" includes tasks created
/// before the period, so completed / created would be misleading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskActivity {
    /// Tasks created during the period.
    pub created: usize,
    /// Tasks completed during the period (and still completed now).
    pub completed: usize,
}

/// Everything known about one habit's check-ins, as of a given day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HabitSummary {
    pub habit: Habit,
    /// All check-in dates, oldest first.
    pub dates: Vec<NaiveDate>,
    pub done_today: bool,
    pub current_streak: usize,
    pub longest_streak: usize,
    /// Days checked in out of days since the habit was created (inclusive).
    pub completion: Ratio,
}

/// One habit's line on the daily dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HabitStatus {
    pub name: String,
    pub done_today: bool,
}

/// Data for `life today`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyDashboard {
    pub date: NaiveDate,
    /// All tasks, whenever they were created.
    pub tasks: TaskCounts,
    /// Tasks created and completed on `date`.
    pub tasks_today: TaskActivity,
    /// Pending tasks due on `date`.
    pub tasks_due_today: usize,
    /// Pending tasks due before `date`.
    pub tasks_overdue: usize,
    /// Active habits only.
    pub habits: Vec<HabitStatus>,
}

impl DailyDashboard {
    pub fn habits_done(&self) -> Ratio {
        Ratio {
            done: self.habits.iter().filter(|habit| habit.done_today).count(),
            total: self.habits.len(),
        }
    }
}

/// One habit's results within a report period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HabitPeriodResult {
    pub name: String,
    /// Days checked in out of days that could have been checked in.
    pub completion: Ratio,
}

/// Data for the weekly and monthly reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodReport {
    /// First day of the period.
    pub start: NaiveDate,
    /// Last day of the period (may be in the future).
    pub end: NaiveDate,
    /// The day the report was made; days after it are not counted.
    pub today: NaiveDate,
    /// Tasks created and tasks completed during the period.
    pub tasks: TaskActivity,
    /// Tasks pending right now (not tied to the period).
    pub tasks_pending_now: usize,
    pub habits: Vec<HabitPeriodResult>,
}

impl PeriodReport {
    /// All active habits combined.
    pub fn habit_completion(&self) -> Ratio {
        self.habits
            .iter()
            .fold(Ratio::default(), |sum, habit| sum.plus(habit.completion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_rounds_to_nearest_whole_number() {
        assert_eq!(Ratio { done: 1, total: 3 }.percent(), Some(33));
        assert_eq!(Ratio { done: 2, total: 3 }.percent(), Some(67));
        assert_eq!(Ratio { done: 1, total: 8 }.percent(), Some(13)); // 12.5 rounds up
        assert_eq!(Ratio { done: 0, total: 4 }.percent(), Some(0));
        assert_eq!(Ratio { done: 4, total: 4 }.percent(), Some(100));
    }

    #[test]
    fn empty_ratio_has_no_percentage() {
        let empty = Ratio::default();

        assert_eq!(empty.percent(), None);
        assert_eq!(empty.to_string(), "0/0 (no data)");
    }

    #[test]
    fn ratio_display_and_sum() {
        let combined = Ratio { done: 2, total: 5 }.plus(Ratio { done: 1, total: 5 });

        assert_eq!(combined, Ratio { done: 3, total: 10 });
        assert_eq!(combined.to_string(), "3/10 (30%)");
    }

    #[test]
    fn task_counts_derive_pending_and_completion() {
        let counts = TaskCounts {
            total: 5,
            completed: 2,
        };

        assert_eq!(counts.pending(), 3);
        assert_eq!(counts.completion().to_string(), "2/5 (40%)");
    }
}
