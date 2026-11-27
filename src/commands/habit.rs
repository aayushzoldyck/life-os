use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};

use super::local_time;
use crate::cli::HabitCommand;
use crate::database::Database;
use crate::models::{Habit, HabitSummary};
use crate::services::HabitService;

/// Runs a `life habit ...` subcommand and prints the result.
pub fn run(command: HabitCommand, database: &Database) -> Result<()> {
    let service = HabitService::new(database.connection());
    let today = Local::now().date_naive();

    match command {
        HabitCommand::Add { name, description } => {
            let habit = service
                .add_habit(&name, description.as_deref())
                .context("Failed to add habit")?;
            println!("Added habit {}: {}", habit.id, habit.name);
        }
        HabitCommand::List => {
            let habits = service.list_habits().context("Failed to list habits")?;
            print_habit_list(&habits);
        }
        HabitCommand::Show { id } => {
            let summary = service
                .habit_summary(id, today)
                .context("Failed to show habit")?;
            print_habit_details(&summary);
        }
        HabitCommand::Check { id } => {
            let newly_recorded = service
                .check_in(id, today)
                .context("Failed to check in habit")?;
            let summary = service
                .habit_summary(id, today)
                .context("Failed to load habit streak")?;
            print_check_in_result(&summary, newly_recorded, today);
        }
        HabitCommand::Undo { id } => {
            let removed = service
                .undo_check_in(id, today)
                .context("Failed to undo check-in")?;
            let summary = service
                .habit_summary(id, today)
                .context("Failed to load habit streak")?;
            print_undo_result(&summary, removed, today);
        }
        HabitCommand::History { id } => {
            let summary = service
                .habit_summary(id, today)
                .context("Failed to load habit history")?;
            print_history(&summary);
        }
        HabitCommand::Archive { id } => {
            let habit = service
                .archive_habit(id)
                .context("Failed to archive habit")?;
            println!(
                "Archived habit {}: {}. Its history is kept.",
                habit.id, habit.name
            );
        }
        HabitCommand::Unarchive { id } => {
            let habit = service
                .unarchive_habit(id)
                .context("Failed to unarchive habit")?;
            println!(
                "Habit {} is active: {}. Its history is unchanged.",
                habit.id, habit.name
            );
        }
    }

    Ok(())
}

fn print_habit_list(habits: &[Habit]) {
    if habits.is_empty() {
        println!("No active habits. Add one with: life habit add \"<name>\"");
        return;
    }

    for habit in habits {
        match &habit.description {
            Some(description) => println!("{:>4}  {}  ({description})", habit.id, habit.name),
            None => println!("{:>4}  {}", habit.id, habit.name),
        }
    }
}

fn print_habit_details(summary: &HabitSummary) {
    let habit = &summary.habit;
    let status = if habit.archived { "archived" } else { "active" };

    println!("ID:             {}", habit.id);
    println!("Name:           {}", habit.name);
    if let Some(description) = &habit.description {
        println!("Description:    {description}");
    }
    println!("Status:         {status}");
    println!("Created:        {}", local_time(&habit.created_at));
    println!("Done today:     {}", yes_no(summary.done_today));
    println!("Current streak: {}", days(summary.current_streak));
    println!("Longest streak: {}", days(summary.longest_streak));
    println!("Total days:     {}", summary.dates.len());
    println!("Completion:     {} since created", summary.completion);
}

fn print_check_in_result(summary: &HabitSummary, newly_recorded: bool, today: NaiveDate) {
    let name = &summary.habit.name;
    if newly_recorded {
        println!("Checked in \"{name}\" for {today}.");
    } else {
        println!("\"{name}\" was already checked in for {today}. Nothing changed.");
    }
    println!("Current streak: {}", days(summary.current_streak));
}

fn print_undo_result(summary: &HabitSummary, removed: bool, today: NaiveDate) {
    let name = &summary.habit.name;
    if removed {
        println!("Removed the check-in for \"{name}\" on {today}.");
    } else {
        println!("\"{name}\" has no check-in for {today}. Nothing changed.");
    }
    println!("Current streak: {}", days(summary.current_streak));
}

fn print_history(summary: &HabitSummary) {
    let name = &summary.habit.name;
    if summary.dates.is_empty() {
        println!("\"{name}\" has no check-ins yet.");
        return;
    }

    println!("History of \"{name}\", oldest first:");
    println!("Check-ins:      {}", summary.dates.len());
    println!("Current streak: {}", days(summary.current_streak));
    println!("Longest streak: {}", days(summary.longest_streak));
    println!();
    for date in &summary.dates {
        println!("  {}", date.format("%Y-%m-%d  %a"));
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// "1 day" / "3 days".
fn days(count: usize) -> String {
    if count == 1 {
        "1 day".to_string()
    } else {
        format!("{count} days")
    }
}
