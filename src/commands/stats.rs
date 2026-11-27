use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};

use crate::cli::StatsCommand;
use crate::database::Database;
use crate::models::{HabitSummary, PeriodReport, TaskCounts};
use crate::services::ReportService;
use crate::services::report_service::{combined_completion, month_range, week_range};

const RULE: &str = "--------------------------------";

/// Runs `life stats [tasks|habits|weekly|monthly]`.
pub fn run(report: Option<StatsCommand>, database: &Database) -> Result<()> {
    let reports = ReportService::new(database.connection());
    let today = Local::now().date_naive();

    match report {
        None => {
            let tasks = reports
                .task_counts()
                .context("Failed to load task statistics")?;
            let habits = reports
                .habit_summaries(today)
                .context("Failed to load habit statistics")?;
            print_overview(&tasks, &habits);
        }
        Some(StatsCommand::Tasks) => {
            let (week_start, week_end) = week_range(today);
            let (month_start, month_end) = month_range(today);
            let all = reports.task_counts();
            let this_week = reports.tasks_created_between(week_start, week_end);
            let this_month = reports.tasks_created_between(month_start, month_end);
            print_task_stats(
                &all.context("Failed to load task statistics")?,
                &this_week.context("Failed to load this week's tasks")?,
                &this_month.context("Failed to load this month's tasks")?,
            );
        }
        Some(StatsCommand::Habits) => {
            let habits = reports
                .habit_summaries(today)
                .context("Failed to load habit statistics")?;
            print_habit_stats(&habits);
        }
        Some(StatsCommand::Weekly) => {
            let (start, end) = week_range(today);
            let report = reports
                .period_report(start, end, today)
                .context("Failed to build weekly report")?;
            print_period_report("WEEKLY REPORT", &report);
        }
        Some(StatsCommand::Monthly) => {
            let (start, end) = month_range(today);
            let report = reports
                .period_report(start, end, today)
                .context("Failed to build monthly report")?;
            print_period_report("MONTHLY REPORT", &report);
        }
    }

    Ok(())
}

fn print_overview(tasks: &TaskCounts, habits: &[HabitSummary]) {
    let check_ins: usize = habits.iter().map(|summary| summary.dates.len()).sum();

    println!("LIFEOS STATISTICS");
    println!("{RULE}");
    println!("Tasks");
    println!("  Total:          {}", tasks.total);
    println!("  Completed:      {}", tasks.completed);
    println!("  Pending:        {}", tasks.pending());
    println!("  Completion:     {}", tasks.completion());
    println!();
    println!("Habits");
    println!("  Active habits:  {}", habits.len());
    println!("  Check-ins:      {check_ins}");
    println!(
        "  Completion:     {}  (days done / days since each habit was created)",
        combined_completion(habits)
    );
}

fn print_task_stats(all: &TaskCounts, this_week: &TaskCounts, this_month: &TaskCounts) {
    println!("TASK STATISTICS");
    println!("{RULE}");
    println!("Total created:    {}", all.total);
    println!("Completed:        {}", all.completed);
    println!("Pending:          {}", all.pending());
    println!("Completion:       {}", all.completion());
    println!();
    println!(
        "Created this week:  {} ({} completed)",
        this_week.total, this_week.completed
    );
    println!(
        "Created this month: {} ({} completed)",
        this_month.total, this_month.completed
    );
}

fn print_habit_stats(habits: &[HabitSummary]) {
    println!("HABIT STATISTICS");
    println!("{RULE}");
    if habits.is_empty() {
        println!("No active habits. Add one with: life habit add \"<name>\"");
        return;
    }

    println!(
        "{:>4}  {:<20} {:>7} {:>7} {:>5}  Completion",
        "ID", "Habit", "Current", "Longest", "Days"
    );
    for summary in habits {
        println!(
            "{:>4}  {:<20} {:>7} {:>7} {:>5}  {}",
            summary.habit.id,
            summary.habit.name,
            summary.current_streak,
            summary.longest_streak,
            summary.dates.len(),
            summary.completion,
        );
    }
    println!();
    println!(
        "Current/Longest are streaks in days. Completion counts days since each habit was created."
    );
    println!("All habits: {}", combined_completion(habits));
}

fn print_period_report(title: &str, report: &PeriodReport) {
    println!("{title}: {}", date_span(report.start, report.end));
    println!("{RULE}");
    if report.end > report.today {
        println!("Counted up to today, {}.", report.today);
        println!();
    }

    println!(
        "Tasks created:   {} ({} completed)",
        report.tasks_created.total, report.tasks_created.completed
    );
    println!();

    println!("Habits");
    if report.habits.is_empty() {
        println!("  No active habits.");
    }
    for habit in &report.habits {
        println!("  {:<20} {}", habit.name, habit.completion);
    }
    println!("  {:<20} {}", "All habits", report.habit_completion());
}

/// "Mon 2026-11-23 to Sun 2026-11-29".
fn date_span(start: NaiveDate, end: NaiveDate) -> String {
    format!(
        "{} to {}",
        start.format("%a %Y-%m-%d"),
        end.format("%a %Y-%m-%d")
    )
}
