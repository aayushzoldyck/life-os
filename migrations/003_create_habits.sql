
-- Habits and their daily check-ins.
--
-- Manual reverse (there are no automatic down-migrations; this deletes all
-- habit data, so back up lifeos.db first):
--   DROP TABLE habit_checkins; DROP TABLE habits; PRAGMA user_version = 2;

CREATE TABLE IF NOT EXISTS habits (
    id INTEGER PRIMARY KEY AUTOINCREMENT,

    name TEXT NOT NULL
        CHECK (length(trim(name)) > 0),

    description TEXT
        CHECK (description IS NULL OR length(trim(description)) > 0),

    archived INTEGER NOT NULL DEFAULT 0
        CHECK (archived IN (0, 1)),

    created_at TEXT NOT NULL DEFAULT (
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    )
);

CREATE TABLE IF NOT EXISTS habit_checkins (
    id INTEGER PRIMARY KEY AUTOINCREMENT,

    habit_id INTEGER NOT NULL
        REFERENCES habits(id),

    -- Local calendar date in YYYY-MM-DD form. `date(x)` returns NULL for
    -- anything that is not a valid date, and `IS` (unlike `=`) treats
    -- NULL as a mismatch, so invalid dates are rejected.
    completed_on TEXT NOT NULL
        CHECK (date(completed_on) IS completed_on),

    created_at TEXT NOT NULL DEFAULT (
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    ),

    -- One check-in per habit per day, enforced by the database itself.
    -- This constraint's index also serves lookups by habit_id.
    UNIQUE (habit_id, completed_on)
);

-- The dashboard and weekly/monthly reports filter check-ins by date.
CREATE INDEX IF NOT EXISTS idx_habit_checkins_completed_on
ON habit_checkins(completed_on);
