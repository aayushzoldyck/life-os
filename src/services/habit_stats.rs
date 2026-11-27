//! Pure calculations on habit check-in dates. No database access here,
//! which makes the date edge cases easy to test.
//!
//! Every function expects `dates` sorted oldest first with no duplicates,
//! which is how `HabitRepository` returns them.

use chrono::NaiveDate;

use crate::models::{Habit, HabitSummary, Ratio};

/// Number of consecutive days, ending today or yesterday, the habit was done.
///
/// A streak stays alive through yesterday: if the habit was done yesterday
/// but not yet today, the day isn't over, so the streak is not broken.
/// Dates after `today` (e.g. from a changed system clock) are ignored.
pub fn current_streak(dates: &[NaiveDate], today: NaiveDate) -> usize {
    let mut past_dates = dates.iter().rev().skip_while(|&&date| date > today);

    let Some(&latest) = past_dates.next() else {
        return 0;
    };
    if latest != today && !is_day_before(latest, today) {
        return 0;
    }

    let mut streak = 1;
    let mut later = latest;
    for &date in past_dates {
        if !is_day_before(date, later) {
            break;
        }
        streak += 1;
        later = date;
    }
    streak
}

/// The longest run of consecutive days ever recorded.
pub fn longest_streak(dates: &[NaiveDate]) -> usize {
    let mut longest = 0;
    let mut current_run = 0;
    let mut previous: Option<NaiveDate> = None;

    for &date in dates {
        current_run = match previous {
            Some(previous_date) if is_day_before(previous_date, date) => current_run + 1,
            _ => 1,
        };
        longest = longest.max(current_run);
        previous = Some(date);
    }
    longest
}

/// Days checked in between `start` and `end` (both inclusive), out of the
/// number of days in that range. An empty range (`start > end`) gives 0/0.
pub fn completion_between(dates: &[NaiveDate], start: NaiveDate, end: NaiveDate) -> Ratio {
    if start > end {
        return Ratio::default();
    }

    let days_in_range = (end - start).num_days() + 1;
    let days_done = dates
        .iter()
        .filter(|date| (start..=end).contains(*date))
        .count();

    Ratio {
        done: days_done,
        // Never negative, because `start <= end` was checked above.
        total: days_in_range as usize,
    }
}

/// Builds the full statistics for one habit as of `today`.
pub fn summarize(habit: Habit, dates: Vec<NaiveDate>, today: NaiveDate) -> HabitSummary {
    HabitSummary {
        done_today: dates.contains(&today),
        current_streak: current_streak(&dates, today),
        longest_streak: longest_streak(&dates),
        completion: completion_between(&dates, habit.created_on(), today),
        habit,
        dates,
    }
}

/// True when `earlier` is exactly one calendar day before `later`.
/// chrono handles month lengths, leap years and year changes.
fn is_day_before(earlier: NaiveDate, later: NaiveDate) -> bool {
    later.pred_opt() == Some(earlier)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("test dates are valid")
    }

    fn dates(texts: &[&str]) -> Vec<NaiveDate> {
        texts.iter().map(|text| date(text)).collect()
    }

    // ---- current streak ----

    #[test]
    fn no_completions_means_no_streak() {
        assert_eq!(current_streak(&[], date("2026-11-27")), 0);
        assert_eq!(longest_streak(&[]), 0);
    }

    #[test]
    fn first_completion_today_starts_streak() {
        let history = dates(&["2026-11-27"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 1);
        assert_eq!(longest_streak(&history), 1);
    }

    #[test]
    fn consecutive_days_ending_today_are_counted() {
        let history = dates(&["2026-11-25", "2026-11-26", "2026-11-27"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 3);
    }

    #[test]
    fn streak_survives_until_today_is_over() {
        // Done yesterday, not yet today: the streak must not reset.
        let history = dates(&["2026-11-24", "2026-11-25", "2026-11-26"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 3);
    }

    #[test]
    fn streak_is_broken_after_a_full_missed_day() {
        let history = dates(&["2026-11-24", "2026-11-25"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 0);
    }

    #[test]
    fn missing_day_splits_streaks() {
        let history = dates(&["2026-11-23", "2026-11-24", "2026-11-26", "2026-11-27"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 2);
        assert_eq!(longest_streak(&history), 2);
    }

    #[test]
    fn dates_after_today_are_ignored() {
        let history = dates(&["2026-11-26", "2026-11-27", "2026-11-29"]);

        assert_eq!(current_streak(&history, date("2026-11-27")), 2);
    }

    // ---- longest streak ----

    #[test]
    fn longest_streak_can_be_in_the_past() {
        let history = dates(&[
            "2026-11-01",
            "2026-11-02",
            "2026-11-03",
            "2026-11-04",
            "2026-11-20",
            "2026-11-21",
        ]);

        assert_eq!(longest_streak(&history), 4);
        assert_eq!(current_streak(&history, date("2026-11-21")), 2);
    }

    // ---- calendar boundaries ----

    #[test]
    fn streak_continues_across_month_boundary() {
        let history = dates(&["2026-04-29", "2026-04-30", "2026-05-01"]);

        assert_eq!(current_streak(&history, date("2026-05-01")), 3);
        assert_eq!(longest_streak(&history), 3);
    }

    #[test]
    fn streak_continues_across_year_boundary() {
        let history = dates(&["2026-12-30", "2026-12-31", "2027-01-01"]);

        assert_eq!(current_streak(&history, date("2027-01-02")), 3);
        assert_eq!(longest_streak(&history), 3);
    }

    #[test]
    fn leap_day_is_a_real_day() {
        // 2028 is a leap year: Feb 28 -> Feb 29 -> Mar 1 is unbroken,
        // but skipping Feb 29 breaks the streak.
        let unbroken = dates(&["2028-02-28", "2028-02-29", "2028-03-01"]);
        let skipped_leap_day = dates(&["2028-02-28", "2028-03-01"]);

        assert_eq!(longest_streak(&unbroken), 3);
        assert_eq!(longest_streak(&skipped_leap_day), 1);
    }

    #[test]
    fn non_leap_february_ends_on_the_28th() {
        let history = dates(&["2027-02-28", "2027-03-01"]);

        assert_eq!(longest_streak(&history), 2);
    }

    // ---- completion percentage ----

    #[test]
    fn completion_counts_only_days_in_range() {
        let history = dates(&["2026-10-31", "2026-11-01", "2026-11-03", "2026-11-08"]);

        let ratio = completion_between(&history, date("2026-11-01"), date("2026-11-07"));

        assert_eq!(ratio, Ratio { done: 2, total: 7 });
        assert_eq!(ratio.percent(), Some(29));
    }

    #[test]
    fn completion_over_empty_range_has_no_data() {
        let history = dates(&["2026-11-01"]);

        let ratio = completion_between(&history, date("2026-11-02"), date("2026-11-01"));

        assert_eq!(ratio, Ratio::default());
        assert_eq!(ratio.percent(), None);
    }

    #[test]
    fn completion_across_year_boundary_counts_days_correctly() {
        let history = dates(&["2026-12-31", "2027-01-01"]);

        let ratio = completion_between(&history, date("2026-12-30"), date("2027-01-02"));

        assert_eq!(ratio, Ratio { done: 2, total: 4 });
    }
}
