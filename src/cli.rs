use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "life",
    version,
    about = "personal command-line operating system",
    long_about = "A local-first productivity application.",
    after_help = "Examples:\n  \
        life today\n  \
        life task add \"Study Rust\" --due tomorrow\n  \
        life task list --overdue\n  \
        life note search rust\n  \
        life habit check 1\n  \
        life backup\n\n\
        Run `life config` to see which database and settings are in use."
)]
pub struct Cli {
    /// `None` when `life` is run with no subcommand.
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Use this database file (overrides LIFEOS_DB and the config file)
    #[arg(long, global = true, value_name = "PATH")]
    pub db: Option<PathBuf>,

    /// Print diagnostic messages (paths, versions, steps) to stderr
    #[arg(short, long, global = true)]
    pub verbose: bool,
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

    /// Replace the current database with a backup (asks for confirmation)
    #[command(long_about = "Replace the current database with a backup.\n\n\
        The backup is checked first (SQLite integrity check, LifeOS schema). \
        Then you are shown what it contains and asked to confirm. Before \
        anything is replaced, the current database is saved as a new \
        lifeos-pre-restore-<date>-<time>.db file in the backups folder, so a \
        restore can always be undone by restoring that file.")]
    Restore {
        /// Backup file to restore from
        path: PathBuf,
    },

    /// Show which database, config file and backups folder are used
    Config,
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

    /// Remove today's check-in (earlier days are never changed)
    Undo {
        /// ID of the habit
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// List every day a habit was done, oldest first, with its streaks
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

    /// Restore an archived habit, with the same ID and full history
    Unarchive {
        /// ID of the habit to restore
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

    /// Find notes whose title or content contains the text (ignores letter case)
    Search {
        /// Text to look for (wrap in quotes if it contains spaces)
        text: String,
    },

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

        /// Due date: YYYY-MM-DD, "today" or "tomorrow"
        #[arg(long, visible_alias = "due-date", value_name = "DATE")]
        due: Option<String>,
    },

    /// List tasks (all of them unless a filter is given)
    #[command(after_help = "Examples:\n  \
        life task list --status pending\n  \
        life task list --overdue\n  \
        life task list --due-today\n  \
        life task list --sort due")]
    List {
        /// Show only pending or only completed tasks
        #[arg(long, value_enum, default_value_t = StatusFilter::All)]
        status: StatusFilter,

        /// Only pending tasks whose due date has passed
        #[arg(long, conflicts_with_all = ["status", "due_today"])]
        overdue: bool,

        /// Only pending tasks due today
        #[arg(long, conflicts_with = "status")]
        due_today: bool,

        /// Order of the list
        #[arg(long, value_enum, default_value_t = SortOrder::Id)]
        sort: SortOrder,
    },

    /// Show the details of one task
    Show {
        /// ID of the task to show
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Change a task's title and/or due date (keeps its done/pending state)
    #[command(group(
        clap::ArgGroup::new("change")
            .required(true)
            .multiple(true)
            .args(["title", "due", "no_due"])
    ))]
    Edit {
        /// ID of the task to edit
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,

        /// New title (wrap in quotes if it contains spaces)
        title: Option<String>,

        /// New due date: YYYY-MM-DD, "today" or "tomorrow"
        #[arg(long, visible_alias = "due-date", value_name = "DATE")]
        due: Option<String>,

        /// Remove the due date
        #[arg(long, conflicts_with = "due")]
        no_due: bool,
    },

    /// Mark a task as done
    Done {
        /// ID of the task to complete
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Mark a done task as pending again
    Undo {
        /// ID of the task to reopen
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },

    /// Delete a task permanently (asks for confirmation)
    Delete {
        /// ID of the task to delete
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        id: i64,
    },
}

/// `task list --status`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFilter {
    All,
    Pending,
    Completed,
}

/// `task list --sort`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    /// Creation order
    Id,
    /// Earliest due date first, tasks without one last
    Due,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_definition_is_valid() {
        // Clap's own consistency checks (duplicate flags, bad defaults, ...).
        Cli::command().debug_assert();
    }

    #[test]
    fn all_top_level_commands_are_registered() {
        let command = Cli::command();
        let names: Vec<&str> = command
            .get_subcommands()
            .map(|sub| sub.get_name())
            .collect();

        assert_eq!(
            names,
            [
                "today", "task", "note", "habit", "stats", "backup", "restore", "config"
            ]
        );
    }

    #[test]
    fn subcommands_parse_into_the_expected_values() {
        let cli = Cli::try_parse_from(["life", "task", "show", "7"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Task(TaskCommand::Show { id: 7 }))
        ));

        let cli =
            Cli::try_parse_from(["life", "note", "edit", "3", "Body", "--title", "T"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Note(NoteCommand::Edit { id: 3, ref content, title: Some(ref title) }))
                if content == "Body" && title == "T"
        ));

        let cli = Cli::try_parse_from(["life", "stats", "weekly"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Stats {
                report: Some(StatsCommand::Weekly)
            })
        ));

        let cli = Cli::try_parse_from(["life", "backup"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Backup { path: None })));
    }

    #[test]
    fn task_list_filters_conflict_where_they_would_contradict() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["life", "task", "list"].iter().chain(args).copied())
        };

        assert!(parse(&["--status", "pending", "--sort", "due"]).is_ok());
        assert!(parse(&["--overdue"]).is_ok());
        assert!(parse(&["--due-today"]).is_ok());
        assert!(parse(&["--overdue", "--due-today"]).is_err());
        assert!(parse(&["--overdue", "--status", "completed"]).is_err());
        assert!(parse(&["--due-today", "--status", "all"]).is_err());
        assert!(parse(&["--status", "done"]).is_err());
    }

    #[test]
    fn task_edit_needs_at_least_one_change() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["life", "task", "edit", "1"].iter().chain(args).copied())
        };

        assert!(parse(&[]).is_err());
        assert!(parse(&["New title"]).is_ok());
        assert!(parse(&["--due", "2026-12-01"]).is_ok());
        assert!(parse(&["--due-date", "2026-12-01"]).is_ok());
        assert!(parse(&["--no-due"]).is_ok());
        assert!(parse(&["Title", "--due", "today"]).is_ok());
        assert!(parse(&["--due", "today", "--no-due"]).is_err());
    }

    #[test]
    fn invalid_ids_are_rejected_by_the_parser() {
        for bad_id in ["0", "-1", "abc", "1.5"] {
            let result = Cli::try_parse_from(["life", "habit", "check", bad_id]);
            assert!(result.is_err(), "id {bad_id:?} should be rejected");
        }
    }

    #[test]
    fn missing_required_arguments_are_rejected() {
        assert!(Cli::try_parse_from(["life", "task", "add"]).is_err());
        assert!(Cli::try_parse_from(["life", "note", "edit", "1"]).is_err());
        assert!(Cli::try_parse_from(["life", "task"]).is_err());
    }
}
