use std::io::{self, Write};

use anyhow::{Context, Result};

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

fn print_note_details(note: &Note) {
    println!("ID:      {}", note.id);
    println!("Title:   {}", note.title);
    println!("Created: {}", note.created_at);
    println!("Updated: {}", note.updated_at);
    println!();
    println!("{}", note.content);
}

/// Asks a yes/no question on the terminal. Only "y" or "yes" count as yes;
/// anything else, including just pressing Enter, means no.
fn confirm(question: &str) -> Result<bool> {
    print!("{question} [y/N] ");
    io::stdout()
        .flush()
        .context("Failed to show confirmation prompt")?;

    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("Failed to read confirmation")?;

    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}
