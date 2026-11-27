# LifeOS

A local-first, command-line productivity app written in Rust. LifeOS keeps
your tasks, notes and daily habits in a single SQLite file on your own
machine. There are no accounts, no network access and no sync.

## Features

| Area      | What works today |
|-----------|------------------|
| Tasks     | Add, list, show, mark done, delete |
| Notes     | Add (with optional title), list, show, edit, delete with confirmation |
| Habits    | Add (with optional description), list, show, daily check-in, history, archive |
| Streaks   | Current streak, longest streak, total days, completion rate |
| Dashboard | `today`: tasks, today's habit check-ins, and a short summary |
| Stats     | Overview, task stats, habit stats, weekly and monthly reports |
| Backup    | `backup`: a verified copy of the whole database in a new file |

## Installation

You need a Rust toolchain (edition 2024, so Rust 1.85 or newer).

```powershell
git clone <your-repo-url> lifeos
cd lifeos
cargo build --release
```

During development, run commands with `cargo run -- <command>`, for example
`cargo run -- today`.

To install it on your PATH:

```powershell
cargo install --path .
```

> **Note:** the installed program is currently called `lifeos.exe` (the
> package name), even though help text calls it `life`. Until a
> `[[bin]] name = "life"` entry is added to `Cargo.toml`, run it as `lifeos`.
> The examples below use `life`.

## Database location

All data lives in one SQLite file. LifeOS picks its location in this order:

1. **`LIFEOS_DB`**: if this environment variable is set and not empty, its
   value is the full path of the database file.
2. **Default**: `%LOCALAPPDATA%\LifeOS\lifeos.db`, usually
   `C:\Users\<you>\AppData\Local\LifeOS\lifeos.db`.
3. If neither variable is available, LifeOS stops with an error. It never
   falls back to the current folder, so your data can't end up split
   across several folders.

The file and its folder are created on first use. Error messages always
include the database path. To back up your data, use `life backup` (see
[Backups](#backups)).

### Using a custom database path

In PowerShell, set `LIFEOS_DB` before running LifeOS:

```powershell
$env:LIFEOS_DB = "E:\LifeOSData\lifeos.db"
life today
```

This only lasts for the current PowerShell window. Each new window uses the
default location again. To clear it in the current window:

```powershell
Remove-Item Env:LIFEOS_DB
```

To make the setting permanent for your Windows user, run the following
once. It takes effect in PowerShell windows opened afterwards:

```powershell
[Environment]::SetEnvironmentVariable("LIFEOS_DB", "E:\LifeOSData\lifeos.db", "User")
```

To undo it, run the same command with `$null` as the value.

Use a full path. A relative path such as `lifeos.db` is resolved against
whichever folder you run the command from.

Pointing `LIFEOS_DB` at a new path starts an empty database there. Your
existing data stays in the old file; LifeOS doesn't move or copy it.

The schema is upgraded automatically when you run a newer LifeOS version:

- **Applied in order:** migrations in `migrations/` run in sequence, and each one runs inside its own transaction.
- **Version tracking:** the number of applied migrations is stored in SQLite's `PRAGMA user_version`.
- **No data loss:** upgrades never delete data.
- **Newer files are refused:** a database written by a newer LifeOS build will not open, so an older build cannot damage it.

## Commands

Run `life --help`, or `life <command> --help`, for details on any command.

### Daily overview

```powershell
life today                      # tasks, today's habits, and a summary
```

### Tasks

```powershell
life task add "Study Rust"
life task list
life task show 1
life task done 1                # running it again is harmless
life task delete 1
```

### Notes

```powershell
life note add "Buy milk and eggs" --title "Shopping"
life note add "My first note"   # without --title, the first line becomes the title
life note list
life note show 1
life note edit 1 "Updated note content"             # keeps the current title
life note edit 1 "New content" --title "New title"
life note delete 1              # asks for confirmation [y/N]
```

### Habits

```powershell
life habit add "Reading" --description "20 pages a day"
life habit list                 # active habits only
life habit show 1               # streaks and completion rate
life habit check 1              # mark as done for today (once per day)
life habit history 1            # every day it was done, newest first
life habit archive 1            # hide it and stop check-ins; history is kept
```

### Statistics

```powershell
life stats                      # overview of tasks and habits
life stats tasks                # totals, plus tasks created this week and month
life stats habits               # per-habit streaks and completion
life stats weekly               # this week, Monday to Sunday
life stats monthly              # this calendar month
```

### Backups

```powershell
life backup                                   # timestamped file in the default backups folder
life backup "E:\LifeOSBackups\my-backup.db"   # a file you choose
```

On success, LifeOS prints the full path of the new backup.

**Default backups folder:** a `backups` folder next to the database file
being backed up. Each backup gets a timestamped name:

```
%LOCALAPPDATA%\LifeOS\backups\lifeos-backup-YYYY-MM-DD-HH-MM-SS.db
```

If `LIFEOS_DB` is set, the default backups folder sits next to *that*
database instead (for example `E:\LifeOSData\backups\` for
`E:\LifeOSData\lifeos.db`). Backups of a test or secondary database never
mix with your main backups.

**Custom path:**
- Give the full path of the backup *file*. A path to an existing folder is rejected with a suggested file name.
- Missing folders are created.
- Paths with spaces work; put them in quotes.

**Existing files:**
- LifeOS never overwrites a file. If the destination already exists, the backup stops with an error and the file is left untouched.
- Pointing the backup at the live database itself is also rejected.
- Old backups are never deleted. Remove them yourself when you no longer need them.

**How it works:**
- LifeOS uses SQLite's `VACUUM INTO`, not a file copy. SQLite writes a complete, compacted copy from a single consistent snapshot, so the backup is safe even if another LifeOS command is running at the same time.
- The finished backup is reopened and must pass SQLite's `integrity_check`.
- Your database itself is only read, never changed.

**Restoring:** a backup is a normal LifeOS database. To look inside it
without touching your real data, point `LIFEOS_DB` at it:

```powershell
$env:LIFEOS_DB = "E:\LifeOSBackups\my-backup.db"
life task list
Remove-Item Env:LIFEOS_DB
```

To restore it for good, close LifeOS and copy the backup over `lifeos.db`.
Make a fresh `life backup` of the current state first.

> **Keep backups somewhere safe.** A backup on the same disk won't help if
> that disk fails or the computer is lost. Copy important backups to an
> external drive or cloud storage.

## How habit statistics are calculated

- **Days:** check-ins are stored as calendar dates in your computer's local time zone.
- **One check-in per day:** each habit can be checked in at most once per day. The database itself enforces this.
- **Current streak:**
  - It counts the run of consecutive days ending **today or yesterday**.
  - A streak is not broken just because you haven't checked in yet today.
  - It drops to 0 once a whole day has been missed.
- **Longest streak:** the longest run of consecutive days ever recorded.
- **Completion rate:**
  - It's days done out of days the habit could have been done. That window starts on the day the habit was created and ends today, inclusive.
  - Weekly and monthly reports use the same rule within their calendar period, so days in the future and days before the habit existed don't count against you.
  - When there's nothing to measure, LifeOS shows `no data` instead of `0%`.
- **Archived habits:** they're left out of the dashboard, the habit list and the statistics. Their history is still stored.

## Example

```text
> life today
================================
          LIFEOS TODAY
================================

Date: 2026-11-27 (Friday)

TASKS
--------------------------------
Total:       2
Completed:   1
Pending:     1

HABITS
--------------------------------
Reading              [Completed]
Learning             [Pending]

DAILY SUMMARY
--------------------------------
Tasks completed:  1/2 (50%)
Habits completed: 1/2 (50%)
1 habit(s) left to check in today, 1 task(s) pending.

================================
```

## Project layout

```
migrations/         SQL schema files, applied in order
src/cli.rs          Command-line definitions (clap)
src/commands/       Connects commands to services and prints output
src/services/       Business rules, validation, streaks and reports
src/repositories/   SQL queries, one repository per table group
src/models/         Plain data types (Task, Note, Habit, report data)
src/database/       Opening SQLite, foreign keys, migrations
```

## Testing

```powershell
cargo test                  # everything: unit tests, then integration tests
cargo test --bins           # unit tests only
cargo test --test cli       # end-to-end CLI tests only
cargo test --test cli note  # only the CLI tests with "note" in their name
```

There are two kinds of tests:

- **Unit tests** live next to the code (`#[cfg(test)]` modules in `src/`).
  They test services, repositories, streak and date logic, migrations,
  backups and the clap command definition directly. They use in-memory
  SQLite databases or temporary files.
- **Integration tests** are in `tests/cli.rs`.
  - They run the **real compiled `lifeos` executable** as a separate process, the way you would from PowerShell.
  - They check its exit code, its output and the resulting database file.
  - Every command is a new process, so persistence between runs is tested too.
  - They cover every command: tasks, notes (including the delete confirmation, by typing answers into the process), habits, `today`, all `stats` reports, `backup`, and database selection through `LIFEOS_DB`.

How the integration tests stay isolated:

- **A private folder per test:** each test creates its own temporary folder in the system temp directory, and deletes it afterwards (even if the test fails). Tests never share a database, so they can run in parallel and in any order.
- **Both locations point at that folder:** each child process gets `LIFEOS_DB` (the test database) *and* `LOCALAPPDATA` (a stand-in default location) pointing inside the test's folder. Even if `LIFEOS_DB` handling broke, a test still couldn't reach your real data.
- **The test process itself is never changed:** environment variables are set only on the child process, never on the test process.

**Automated tests never use your real `%LOCALAPPDATA%\LifeOS\lifeos.db`,
and never create backups next to it.**

The full check used before each change:

```powershell
cargo fmt --check
cargo check
cargo clippy -- -D warnings
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## Current limitations

- **Binary name:** the installed binary is named `lifeos`, not `life` (see Installation).
- **Tasks:**
  - Tasks have no due dates, priorities or editing.
  - There is no record of *when* a task was completed. Because of that, "completed" counts in reports are about tasks *created* in the period, not completed in it.
  - Deleting a task does not ask for confirmation.
- **Habits:**
  - You can only check in for today: there's no backfilling a missed day and no undoing a check-in.
  - An archived habit cannot be restored from the CLI.
- **Notes:** notes are single command-line strings. There's no editor integration and no search.
- **No export, sync or restore command:** there is no export, import or sync. `life backup` creates backups, but restoring one is a manual file copy, and old backups are never pruned automatically.
- **Time zone changes:** dates use your computer's time zone. If the time zone changes, past check-ins keep the dates they were recorded with.
