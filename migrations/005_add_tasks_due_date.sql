-- Optional due date for tasks: a local calendar date in YYYY-MM-DD form,
-- like habit_checkins.completed_on. NULL means "no due date". Existing tasks
-- get NULL, so nothing about them changes.
--
-- `date(x) IS x` rejects anything that is not a valid YYYY-MM-DD date
-- (see 003_create_habits.sql).
--
-- Manual reverse (back up lifeos.db first):
--   DROP INDEX idx_tasks_due_date;
--   ALTER TABLE tasks DROP COLUMN due_date; PRAGMA user_version = 4;

ALTER TABLE tasks ADD COLUMN due_date TEXT
    CHECK (due_date IS NULL OR date(due_date) IS due_date);

-- `task list --overdue / --due-today` and the dashboard filter on it.
CREATE INDEX IF NOT EXISTS idx_tasks_due_date
ON tasks(due_date);
