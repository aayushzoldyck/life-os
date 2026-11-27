//! Command handlers: connect parsed CLI input to services and print results.
//! The small helpers below are shared by several handlers.

use std::io::{self, Write};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, Utc};

pub mod backup;
pub mod config;
pub mod habit;
pub mod note;
pub mod restore;
pub mod stats;
pub mod task;
pub mod today;

/// Asks a yes/no question on the terminal. Only "y" or "yes" (any letter
/// case) count as yes; anything else, including just pressing Enter or
/// closed input, means no.
pub fn confirm(question: &str) -> Result<bool> {
    // Written and flushed explicitly, so a prompt that can't be shown is an
    // error (and nothing happens) rather than a silent "yes" path.
    let mut out = io::stdout();
    write!(out, "{question} [y/N] ")
        .and_then(|()| out.flush())
        .context("Failed to show confirmation prompt")?;

    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("Failed to read confirmation")?;

    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// Formats a stored UTC timestamp in the user's local time zone,
/// e.g. `2026-11-27 20:15`. Every command displays timestamps this way.
pub fn local_time(timestamp: &DateTime<Utc>) -> String {
    timestamp
        .with_timezone(&Local)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}
