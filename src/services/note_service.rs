use rusqlite::Connection;
use thiserror::Error;

use crate::models::Note;
use crate::repositories::NoteRepository;

#[derive(Debug, Error)]
pub enum NoteError {
    #[error("note title cannot be empty")]
    EmptyTitle,

    #[error("note content cannot be empty")]
    EmptyContent,

    #[error("search text cannot be empty")]
    EmptySearch,

    #[error("note {0} does not exist")]
    NotFound(i64),

    #[error("database operation failed")]
    Database(#[from] rusqlite::Error),
}

/// Note business rules: validates input and turns missing records into errors.
pub struct NoteService<'a> {
    repository: NoteRepository<'a>,
}

impl<'a> NoteService<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self {
            repository: NoteRepository::new(connection),
        }
    }

    /// Creates a note. Without an explicit title, the first line of the
    /// content is used. Surrounding whitespace is trimmed from both.
    pub fn add_note(&self, content: &str, title: Option<&str>) -> Result<Note, NoteError> {
        let content = validate_content(content)?;
        let title = match title {
            Some(title) => validate_title(title)?,
            None => first_line(content),
        };

        Ok(self.repository.create(title, content)?)
    }

    pub fn list_notes(&self) -> Result<Vec<Note>, NoteError> {
        Ok(self.repository.list()?)
    }

    /// Notes whose title or content contains `text` (surrounding whitespace
    /// ignored; ASCII letter case ignored), oldest first.
    pub fn search_notes(&self, text: &str) -> Result<Vec<Note>, NoteError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NoteError::EmptySearch);
        }
        Ok(self.repository.search(text)?)
    }

    pub fn get_note(&self, id: i64) -> Result<Note, NoteError> {
        self.repository.get(id)?.ok_or(NoteError::NotFound(id))
    }

    /// Replaces a note's content. The title only changes when one is given.
    pub fn edit_note(
        &self,
        id: i64,
        content: &str,
        title: Option<&str>,
    ) -> Result<Note, NoteError> {
        let content = validate_content(content)?;
        let title = title.map(validate_title).transpose()?;

        self.repository
            .update(id, content, title)?
            .ok_or(NoteError::NotFound(id))
    }

    pub fn delete_note(&self, id: i64) -> Result<(), NoteError> {
        if self.repository.delete(id)? {
            Ok(())
        } else {
            Err(NoteError::NotFound(id))
        }
    }
}

/// Returns the trimmed content, or an error if nothing is left.
fn validate_content(content: &str) -> Result<&str, NoteError> {
    let content = content.trim();
    if content.is_empty() {
        return Err(NoteError::EmptyContent);
    }
    Ok(content)
}

/// Returns the trimmed title, or an error if nothing is left.
fn validate_title(title: &str) -> Result<&str, NoteError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(NoteError::EmptyTitle);
    }
    Ok(title)
}

/// The first line of already-trimmed, non-empty content (itself never empty).
fn first_line(content: &str) -> &str {
    content.lines().next().unwrap_or(content).trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::database::test_support::TempDatabaseFile;
    use crate::services::TaskService;

    fn test_database() -> Database {
        Database::in_memory().expect("in-memory database should open")
    }

    // ---- creation ----

    #[test]
    fn add_note_with_title_stores_title_and_content() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        let note = service
            .add_note("  Buy milk and eggs  ", Some("  Shopping  "))
            .unwrap();

        assert_eq!(note.id, 1);
        assert_eq!(note.title, "Shopping");
        assert_eq!(note.content, "Buy milk and eggs");
        assert_eq!(note.created_at, note.updated_at);
    }

    #[test]
    fn add_note_without_title_uses_first_line_of_content() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        let note = service
            .add_note("\n  Rust ideas  \nTry the borrow checker", None)
            .unwrap();

        assert_eq!(note.title, "Rust ideas");
        assert_eq!(note.content, "Rust ideas  \nTry the borrow checker");
    }

    #[test]
    fn add_note_rejects_empty_title() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        let result = service.add_note("Some content", Some("   "));

        assert!(matches!(result, Err(NoteError::EmptyTitle)));
        assert!(service.list_notes().unwrap().is_empty());
    }

    #[test]
    fn add_note_rejects_empty_content() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        assert!(matches!(
            service.add_note("", None),
            Err(NoteError::EmptyContent)
        ));
        assert!(matches!(
            service.add_note(" \t\n ", Some("Title")),
            Err(NoteError::EmptyContent)
        ));
        assert!(service.list_notes().unwrap().is_empty());
    }

    // ---- retrieval ----

    #[test]
    fn list_notes_returns_all_notes_in_creation_order() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        service.add_note("First", None).unwrap();
        service.add_note("Second", None).unwrap();

        let titles: Vec<String> = service
            .list_notes()
            .unwrap()
            .into_iter()
            .map(|note| note.title)
            .collect();

        assert_eq!(titles, ["First", "Second"]);
    }

    #[test]
    fn list_notes_returns_empty_list_when_no_notes_exist() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        assert!(service.list_notes().unwrap().is_empty());
    }

    #[test]
    fn get_note_returns_existing_note() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        let created = service.add_note("My first note", None).unwrap();

        assert_eq!(service.get_note(created.id).unwrap(), created);
    }

    // ---- search ----

    #[test]
    fn search_matches_title_or_content_ignoring_ascii_case() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        service
            .add_note("Borrow checker", Some("Rust ideas"))
            .unwrap();
        service
            .add_note("Learn RUST macros", Some("Weekend"))
            .unwrap();
        service.add_note("Buy milk", Some("Shopping")).unwrap();

        let ids: Vec<i64> = service
            .search_notes("  rust ")
            .unwrap()
            .iter()
            .map(|note| note.id)
            .collect();

        assert_eq!(ids, [1, 2]);
        assert!(service.search_notes("python").unwrap().is_empty());
    }

    #[test]
    fn search_treats_like_wildcards_literally() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        service.add_note("100% done", None).unwrap();
        service.add_note("snake_case", None).unwrap();
        service.add_note("plain text", None).unwrap();

        let titles = |query: &str| -> Vec<String> {
            service
                .search_notes(query)
                .unwrap()
                .into_iter()
                .map(|note| note.title)
                .collect()
        };

        assert_eq!(titles("%"), ["100% done"]);
        assert_eq!(titles("_"), ["snake_case"]);
        assert!(titles(r"\").is_empty());
    }

    #[test]
    fn search_rejects_empty_text() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        for query in ["", "   "] {
            assert!(matches!(
                service.search_notes(query),
                Err(NoteError::EmptySearch)
            ));
        }
    }

    // ---- editing ----

    #[test]
    fn edit_note_replaces_content_and_keeps_title() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        let note = service.add_note("My first note", None).unwrap();

        let edited = service
            .edit_note(note.id, "Updated note content", None)
            .unwrap();

        assert_eq!(edited.title, "My first note");
        assert_eq!(edited.content, "Updated note content");
        assert_eq!(edited.created_at, note.created_at);
        assert_eq!(service.get_note(note.id).unwrap(), edited);
    }

    #[test]
    fn edit_note_with_title_replaces_title() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        let note = service.add_note("Old", None).unwrap();

        let edited = service
            .edit_note(note.id, "New content", Some("New title"))
            .unwrap();

        assert_eq!(edited.title, "New title");
        assert_eq!(edited.content, "New content");
    }

    #[test]
    fn edit_note_rejects_empty_content_and_title_without_changes() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        let note = service.add_note("Keep me", None).unwrap();

        assert!(matches!(
            service.edit_note(note.id, "  ", None),
            Err(NoteError::EmptyContent)
        ));
        assert!(matches!(
            service.edit_note(note.id, "New", Some("")),
            Err(NoteError::EmptyTitle)
        ));
        assert_eq!(service.get_note(note.id).unwrap(), note);
    }

    // ---- deletion ----

    #[test]
    fn delete_note_removes_only_that_note() {
        let database = test_database();
        let service = NoteService::new(database.connection());
        let keep = service.add_note("Keep me", None).unwrap();
        let remove = service.add_note("Remove me", None).unwrap();

        service.delete_note(remove.id).unwrap();

        assert!(matches!(
            service.get_note(remove.id),
            Err(NoteError::NotFound(_))
        ));
        assert_eq!(service.list_notes().unwrap(), [keep]);
    }

    // ---- missing IDs ----

    #[test]
    fn operations_on_missing_note_report_not_found() {
        let database = test_database();
        let service = NoteService::new(database.connection());

        assert!(matches!(service.get_note(42), Err(NoteError::NotFound(42))));
        assert!(matches!(
            service.edit_note(42, "Content", None),
            Err(NoteError::NotFound(42))
        ));
        assert!(matches!(
            service.delete_note(42),
            Err(NoteError::NotFound(42))
        ));
    }

    // ---- independence from tasks ----

    #[test]
    fn note_operations_do_not_affect_tasks() {
        let database = test_database();
        let tasks = TaskService::new(database.connection());
        let notes = NoteService::new(database.connection());
        tasks.add_task("Study Rust", None).unwrap();
        tasks.add_task("Build LifeOS", None).unwrap();
        tasks.complete_task(1).unwrap();
        let tasks_before = tasks.list_tasks().unwrap();

        // Notes get their own IDs, so note 1 and task 1 are different records.
        let note = notes.add_note("Note one", None).unwrap();
        notes.edit_note(note.id, "Edited", Some("Title")).unwrap();
        notes.delete_note(note.id).unwrap();

        assert_eq!(tasks.list_tasks().unwrap(), tasks_before);
    }

    // ---- persistence ----

    #[test]
    fn notes_survive_closing_and_reopening_the_database() {
        let temp_file = TempDatabaseFile::new("note-persistence");

        {
            let database = Database::open(temp_file.path()).unwrap();
            let service = NoteService::new(database.connection());
            service.add_note("Persist me", None).unwrap();
            service.add_note("Draft", None).unwrap();
            service.edit_note(2, "Final", Some("Edited")).unwrap();
        } // `database` is dropped here, closing the connection.

        let database = Database::open(temp_file.path()).unwrap();
        let service = NoteService::new(database.connection());
        let notes = service.list_notes().unwrap();

        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].content, "Persist me");
        assert_eq!(notes[1].title, "Edited");
        assert_eq!(notes[1].content, "Final");
    }
}
