use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "life",
    version,
    about = "personal command-line operating system",
    long_about = "A local-first productivity application."
)]
pub struct Cli {
    /// `None` when `life` is run with no subcommand.
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Display today's overview
    Today,

    /// Manage your tasks
    #[command(subcommand)]
    Task(TaskCommand),

    /// Manage your notes
    #[command(subcommand)]
    Note(NoteCommand),

    /// Track daily habits
    #[command(subcommand)]
    Habit(HabitCommand),

    /// Show productivity statistics (overview when no report is given)
    Stats {
        #[command(subcommand)]
        report: Option<StatsCommand>,
    },

    /// Save a complete, verified copy of the database to a new file
    Backup {
        /// Backup file to create; it must not exist yet
        /// [default: backups\lifeos-backup-<date>-<time>.db next to the database]
        path: Option<PathBuf>,
    },
}

#[derive(Subcommand, Debug)]
pub enum StatsCommand {
    /// Task totals, plus tasks created this week and this month
    Tasks,

    /// Streaks and completion rate for each active habit
    Habits,

    /// Report for this calendar week (Monday to Sunday)
    Weekly,

    /// Report for this calendar month
    Monthly,
}

#[derive(Subcommand, Debug)]
pub enum HabitCommand {
    /// Add a new habit
    Add {
        /// Habit name (wrap in quotes if it contains spaces)
        name: String,

        /// Optional longer description
        #[arg(short, long)]
        description: Option<String>,
    },

    /// List active (not archived) habits
    List,

    /// Show a habit with its streaks and completion rate
    Show {
        /// ID of the habit to show
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Mark a habit as done for today
    Check {
        /// ID of the habit to check in
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// List every day a habit was done, newest first
    History {
        /// ID of the habit
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Archive a habit: hide it and stop check-ins, but keep its history
    Archive {
        /// ID of the habit to archive
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },
}

#[derive(Subcommand, Debug)]
pub enum NoteCommand {
    /// Add a new note
    Add {
        /// Note content (wrap in quotes if it contains spaces)
        content: String,

        /// Note title [default: first line of the content]
        #[arg(short, long)]
        title: Option<String>,
    },

    /// List all notes
    List,

    /// Show the full content of one note
    Show {
        /// ID of the note to show
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Replace the content of a note
    Edit {
        /// ID of the note to edit
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,

        /// New note content
        content: String,

        /// New title [default: keep the current title]
        #[arg(short, long)]
        title: Option<String>,
    },

    /// Delete a note permanently (asks for confirmation)
    Delete {
        /// ID of the note to delete
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },
}

#[derive(Subcommand, Debug)]
pub enum TaskCommand {
    /// Add a new task
    Add {
        /// Task title (wrap in quotes if it contains spaces)
        title: String,
    },

    /// List all tasks
    List,

    /// Show the details of one task
    Show {
        /// ID of the task to show
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Mark a task as done
    Done {
        /// ID of the task to complete
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Delete a task permanently
    Delete {
        /// ID of the task to delete
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },
}
