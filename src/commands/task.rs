use anyhow::{Context, Result};

use crate::cli::TaskCommand;
use crate::database::Database;
use crate::models::Task;
use crate::services::TaskService;

/// Runs a `life task ...` subcommand and prints the result.
pub fn run(command: TaskCommand, database: &Database) -> Result<()> {
    let service = TaskService::new(database.connection());

    match command {
        TaskCommand::Add { title } => {
            let task = service.add_task(&title).context("Failed to add task")?;
            println!("Added task {}: {}", task.id, task.title);
        }
        TaskCommand::List => {
            let tasks = service.list_tasks().context("Failed to list tasks")?;
            print_task_list(&tasks);
        }
        TaskCommand::Show { id } => {
            let task = service.get_task(id).context("Failed to show task")?;
            print_task_details(&task);
        }
        TaskCommand::Done { id } => {
            let task = service
                .complete_task(id)
                .context("Failed to complete task")?;
            println!("Completed task {}: {}", task.id, task.title);
        }
        TaskCommand::Delete { id } => {
            service.delete_task(id).context("Failed to delete task")?;
            println!("Deleted task {id}");
        }
    }

    Ok(())
}

fn print_task_list(tasks: &[Task]) {
    if tasks.is_empty() {
        println!("No tasks yet. Add one with: life task add \"<title>\"");
        return;
    }

    for task in tasks {
        println!("{:>4}  {}  {}", task.id, checkbox(task), task.title);
    }
}

fn print_task_details(task: &Task) {
    let status = if task.completed { "done" } else { "pending" };

    println!("ID:      {}", task.id);
    println!("Title:   {}", task.title);
    println!("Status:  {status}");
    println!("Created: {}", task.created_at);
    println!("Updated: {}", task.updated_at);
}

fn checkbox(task: &Task) -> &'static str {
    if task.completed { "[x]" } else { "[ ]" }
}
