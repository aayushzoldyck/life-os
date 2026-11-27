use anyhow::{Context, Result};

use super::{confirm, local_time};
use crate::cli::NoteCommand;
use crate::database::Database;
use crate::models::Note;
use crate::services::NoteService;

/// Runs a `life note ...` subcommand and prints the result.
pub fn run(command: NoteCommand, database: &Database) -> Result<()> {
    let service = NoteService::new(database.connection());

    match command {
        NoteCommand::Add { content, title } => {
            let note = service
                .add_note(&content, title.as_deref())
                .context("Failed to add note")?;
            println!("Added note {}: {}", note.id, note.title);
        }
        NoteCommand::List => {
            let notes = service.list_notes().context("Failed to list notes")?;
            print_note_list(&notes);
        }
        NoteCommand::Search { text } => {
            let notes = service
                .search_notes(&text)
                .context("Failed to search notes")?;
            print_search_results(&notes, text.trim());
        }
        NoteCommand::Show { id } => {
            let note = service.get_note(id).context("Failed to show note")?;
            print_note_details(&note);
        }
        NoteCommand::Edit { id, content, title } => {
            let note = service
                .edit_note(id, &content, title.as_deref())
                .context("Failed to edit note")?;
            println!("Updated note {}: {}", note.id, note.title);
        }
        NoteCommand::Delete { id } => {
            // Look the note up first, so a missing ID fails before we ask,
            // and the prompt can show what is about to be deleted.
            let note = service.get_note(id).context("Failed to delete note")?;

            let question = format!("Delete note {} \"{}\"?", note.id, note.title);
            if !confirm(&question)? {
                println!("Cancelled. Note {id} was not deleted.");
                return Ok(());
            }

            service.delete_note(id).context("Failed to delete note")?;
            println!("Deleted note {id}");
        }
    }

    Ok(())
}

fn print_note_list(notes: &[Note]) {
    if notes.is_empty() {
        println!("No notes yet. Add one with: life note add \"<content>\"");
        return;
    }

    for note in notes {
        println!("{:>4}  {}", note.id, note.title);
    }
}

fn print_search_results(notes: &[Note], text: &str) {
    match notes.len() {
        0 => {
            println!("No notes match \"{text}\".");
            return;
        }
        1 => println!("1 note matches \"{text}\":"),
        count => println!("{count} notes match \"{text}\":"),
    }

    for note in notes {
        println!("{:>4}  {}", note.id, note.title);
        // When the title doesn't explain the match, show where it is.
        if !contains_ignoring_case(&note.title, text)
            && let Some(line) = matching_line(&note.content, text)
        {
            println!("        {line}");
        }
    }
}

/// The first content line containing `text`, trimmed and shortened.
fn matching_line(content: &str, text: &str) -> Option<String> {
    const MAX_CHARS: usize = 70;

    let line = content
        .lines()
        .find(|line| contains_ignoring_case(line, text))?
        .trim();
    if line.chars().count() <= MAX_CHARS {
        return Some(line.to_string());
    }
    let short: String = line.chars().take(MAX_CHARS).collect();
    Some(format!("{short}..."))
}

/// Same matching rule as the database search: ASCII letter case is ignored.
fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn print_note_details(note: &Note) {
    println!("ID:      {}", note.id);
    println!("Title:   {}", note.title);
    println!("Created: {}", local_time(&note.created_at));
    println!("Updated: {}", local_time(&note.updated_at));
    println!();
    println!("{}", note.content);
}
