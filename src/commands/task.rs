use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};

use super::{confirm, local_time};
use crate::cli::{SortOrder, StatusFilter, TaskCommand};
use crate::database::Database;
use crate::models::{Task, TaskFilter, TaskSort};
use crate::services::TaskService;
use crate::services::task_service::parse_due_date;

/// Runs a `life task ...` subcommand and prints the result.
pub fn run(command: TaskCommand, database: &Database) -> Result<()> {
    let service = TaskService::new(database.connection());
    let today = Local::now().date_naive();

    match command {
        TaskCommand::Add { title, due } => {
            let due = due.map(|text| parse_due_date(&text, today)).transpose()?;
            let task = service
                .add_task(&title, due)
                .context("Failed to add task")?;
            println!(
                "Added task {}: {}{}",
                task.id,
                task.title,
                due_note(&task, today)
            );
        }
        TaskCommand::List {
            status,
            overdue,
            due_today,
            sort,
        } => {
            let filter = match (overdue, due_today, status) {
                (true, _, _) => TaskFilter::Overdue(today),
                (_, true, _) => TaskFilter::DueOn(today),
                (_, _, StatusFilter::All) => TaskFilter::All,
                (_, _, StatusFilter::Pending) => TaskFilter::Pending,
                (_, _, StatusFilter::Completed) => TaskFilter::Completed,
            };
            let sort = match sort {
                SortOrder::Id => TaskSort::Id,
                SortOrder::Due => TaskSort::DueDate,
            };
            let tasks = service
                .find_tasks(filter, sort)
                .context("Failed to list tasks")?;
            print_task_list(&tasks, filter, today);
        }
        TaskCommand::Show { id } => {
            let task = service.get_task(id).context("Failed to show task")?;
            print_task_details(&task, today);
        }
        TaskCommand::Edit {
            id,
            title,
            due,
            no_due,
        } => {
            let due_change = match (due, no_due) {
                (Some(text), _) => Some(Some(parse_due_date(&text, today)?)),
                (None, true) => Some(None),
                (None, false) => None,
            };
            let task = service
                .edit_task(id, title.as_deref(), due_change)
                .context("Failed to edit task")?;
            println!(
                "Updated task {}: {}{}",
                task.id,
                task.title,
                due_note(&task, today)
            );
        }
        TaskCommand::Done { id } => {
            let task = service
                .complete_task(id)
                .context("Failed to complete task")?;
            println!("Completed task {}: {}", task.id, task.title);
        }
        TaskCommand::Undo { id } => {
            let task = service.undo_task(id).context("Failed to undo task")?;
            println!("Task {} is pending: {}", task.id, task.title);
        }
        TaskCommand::Delete { id } => {
            // Look the task up first, so a missing ID fails before we ask,
            // and the prompt can show what is about to be deleted.
            let task = service.get_task(id).context("Failed to delete task")?;

            let question = format!("Delete task {} \"{}\"?", task.id, task.title);
            if !confirm(&question)? {
                println!("Cancelled. Task {id} was not deleted.");
                return Ok(());
            }

            service.delete_task(id).context("Failed to delete task")?;
            println!("Deleted task {id}");
        }
    }

    Ok(())
}

fn print_task_list(tasks: &[Task], filter: TaskFilter, today: NaiveDate) {
    if tasks.is_empty() {
        match filter {
            TaskFilter::All => println!("No tasks yet. Add one with: life task add \"<title>\""),
            TaskFilter::Pending => println!("No pending tasks."),
            TaskFilter::Completed => println!("No completed tasks."),
            TaskFilter::Overdue(_) => println!("No overdue tasks."),
            TaskFilter::DueOn(_) => println!("No pending tasks due today."),
        }
        return;
    }

    for task in tasks {
        println!(
            "{:>4}  {}  {}{}",
            task.id,
            checkbox(task),
            task.title,
            due_note(task, today)
        );
    }
}

fn print_task_details(task: &Task, today: NaiveDate) {
    let status = if task.completed { "done" } else { "pending" };

    println!("ID:        {}", task.id);
    println!("Title:     {}", task.title);
    println!("Status:    {status}");
    if let Some(due) = task.due_date {
        let overdue = if task.is_overdue(today) {
            " (overdue)"
        } else {
            ""
        };
        println!("Due:       {due}{overdue}");
    }
    println!("Created:   {}", local_time(&task.created_at));
    if let Some(completed_at) = &task.completed_at {
        println!("Completed: {}", local_time(completed_at));
    }
    println!("Updated:   {}", local_time(&task.updated_at));
}

/// `  (due 2026-12-01)`, `  (due today)`, `  (overdue, due 2026-11-20)`, or
/// nothing when the task has no due date.
fn due_note(task: &Task, today: NaiveDate) -> String {
    let Some(due) = task.due_date else {
        return String::new();
    };
    if task.is_overdue(today) {
        format!("  (overdue, due {due})")
    } else if due == today {
        "  (due today)".to_string()
    } else {
        format!("  (due {due})")
    }
}

fn checkbox(task: &Task) -> &'static str {
    if task.completed { "[x]" } else { "[ ]" }
}
