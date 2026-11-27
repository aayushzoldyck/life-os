use anyhow::{Context, Result};
use chrono::Local;

use crate::database::Database;
use crate::models::DailyDashboard;
use crate::services::ReportService;

const WIDE_RULE: &str = "================================";
const RULE: &str = "--------------------------------";

/// Runs `life today`: the daily overview of tasks and habits.
pub fn run(database: &Database) -> Result<()> {
    let today = Local::now().date_naive();
    let dashboard = ReportService::new(database.connection())
        .daily_dashboard(today)
        .context("Failed to load today's overview")?;

    print_dashboard(&dashboard);
    Ok(())
}

fn print_dashboard(dashboard: &DailyDashboard) {
    println!("{WIDE_RULE}");
    println!("          LIFEOS TODAY");
    println!("{WIDE_RULE}");
    println!();
    println!("Date: {}", dashboard.date.format("%Y-%m-%d (%A)"));
    println!();

    println!("TASKS");
    println!("{RULE}");
    println!("Total tasks:      {}", dashboard.tasks.total);
    println!("Completed:        {}", dashboard.tasks.completed);
    println!("Pending:          {}", dashboard.tasks.pending());
    println!("Completed today:  {}", dashboard.tasks_today.completed);
    println!("Created today:    {}", dashboard.tasks_today.created);
    println!("Due today:        {}", dashboard.tasks_due_today);
    println!("Overdue:          {}", dashboard.tasks_overdue);
    println!();

    println!("HABITS");
    println!("{RULE}");
    if dashboard.habits.is_empty() {
        println!("No active habits.");
    }
    for habit in &dashboard.habits {
        let status = if habit.done_today {
            "[Completed]"
        } else {
            "[Pending]"
        };
        println!("{:<20} {status}", habit.name);
    }
    println!();

    println!("DAILY SUMMARY");
    println!("{RULE}");
    println!("Tasks completed today: {}", dashboard.tasks_today.completed);
    println!("Habits completed:      {}", dashboard.habits_done());
    println!("{}", summary_message(dashboard));
    if dashboard.tasks_overdue > 0 {
        println!(
            "{} task(s) overdue. See them with: life task list --overdue",
            dashboard.tasks_overdue
        );
    }
    println!();
    println!("{WIDE_RULE}");
}

/// One short sentence about what is left to do today.
fn summary_message(dashboard: &DailyDashboard) -> String {
    let habits = dashboard.habits_done();
    let habits_left = habits.total - habits.done;
    let tasks_left = dashboard.tasks.pending();

    if dashboard.tasks.total == 0 && habits.total == 0 {
        return "Nothing tracked yet. Start with: life task add \"...\" or life habit add \"...\""
            .to_string();
    }

    match (habits_left, tasks_left) {
        (0, 0) => "Everything is done. Great work!".to_string(),
        (0, tasks) => format!("All habits done today. {tasks} task(s) still pending."),
        (habits, 0) => format!("No pending tasks. {habits} habit(s) left to check in today."),
        (habits, tasks) => {
            format!("{habits} habit(s) left to check in today, {tasks} task(s) pending.")
        }
    }
}
