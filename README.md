# LifeOS

A local-first, command-line productivity app written in Rust. LifeOS keeps
your tasks, notes and daily habits in a single SQLite file on your own
machine. There are no accounts, no network access and no sync.

## Features

| Area      | What works today |
|-----------|------------------|
| Tasks     | Add, list, show, edit, mark done, undo, delete with confirmation; optional due dates; filter by status, overdue or due today; sort by due date; completion times recorded |
| Notes     | Add (with optional title), list, search, show, edit, delete with confirmation |
| Habits    | Add (with optional description), list, show, daily check-in, undo today's check-in, history, archive, unarchive |
| Streaks   | Current streak, longest streak, total days, completion rate |
| Dashboard | `today`: task totals, tasks completed, created and due today, overdue tasks, today's habit check-ins, and a short summary |
| Stats     | Overview, task stats, habit stats, weekly and monthly reports |
| Backup    | `backup`: a verified copy of the whole database in a new file |
| Restore   | `restore`: checks a backup, asks for confirmation, saves a safety copy, then replaces the database |
| Config    | `--db` option, `LIFEOS_DB`, optional config file; `config` shows what is in use; `--verbose` diagnostics |

## Installation

You need:

- **Rust 1.89 or newer** (`rustc --version` to check, `rustup update` to
  upgrade). This is the minimum required by the `rusqlite` dependency, and it
  is declared as `rust-version` in `Cargo.toml`.
- **A C compiler**, because SQLite is compiled into the program (no separate
  SQLite installation is needed):
  - Windows: the "Desktop development with C++" workload of Visual Studio
    Build Tools (the same thing `rustup` asks for on Windows).
  - Linux: `gcc` or `clang` (e.g. `sudo apt install build-essential`).
  - macOS: the Xcode command line tools (`xcode-select --install`).

### Platform support

| Platform | Status |
|----------|--------|
| Windows 10/11 (x86_64, MSVC) | Built and fully tested (unit and integration tests) |
| Linux    | **Unverified.** Supported in the code (XDG data folder) and its path rules are unit-tested, but it has not been built or run on Linux |
| macOS    | **Unverified.** Supported in the code (`~/Library/Application Support`) and its path rules are unit-tested, but it has not been built or run on macOS |

No code is Windows-only. If you build on Linux or macOS, run `cargo test`
first and please report anything that fails.

```powershell
git clone <your-repo-url> lifeos
cd lifeos
cargo build --release
```

The program is called `life` (`life.exe` on Windows). The release build is
at `target\release\life.exe` (`target/release/life` on Linux and macOS):

```powershell
.\target\release\life.exe --help
```

During development, run commands with `cargo run -- <command>`, for example
`cargo run -- today`. This uses your **real** database like any other `life`
command. To experiment safely, give it a throwaway file:
`cargo run -- --db E:\LifeOSTest\scratch.db today`.

To install `life` on your PATH (into `%USERPROFILE%\.cargo\bin`, or
`~/.cargo/bin` on Linux and macOS):

```powershell
cargo install --path .
life --version
```

## Database location

All data lives in one SQLite file. LifeOS picks its location in this order
(the first one that is set wins):

1. **`--db <PATH>`** on the command line, e.g. `life --db E:\test.db today`.
   It works before or after the subcommand.
2. **`LIFEOS_DB`**: if this environment variable is set and not empty, its
   value is the full path of the database file.
3. **`database = <PATH>`** in the [config file](#configuration-file).
4. **Default**: `lifeos.db` in the LifeOS data folder:

   | Platform | Data folder |
   |----------|-------------|
   | Windows  | `%LOCALAPPDATA%\LifeOS`, usually `C:\Users\<you>\AppData\Local\LifeOS` |
   | macOS    | `~/Library/Application Support/LifeOS` |
   | Linux    | `$XDG_DATA_HOME/lifeos`, or `~/.local/share/lifeos` |

5. If none of these is available, LifeOS stops with an error. It never
   falls back to the current folder, so your data can't end up split
   across several folders.

Run `life config` to see which database, config file and backups folder are
in use, and which rule chose the database. It never opens or creates
anything, so it also works when the database can't be opened.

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

On Linux and macOS, use `export LIFEOS_DB="$HOME/LifeOSData/lifeos.db"`
(add it to your shell profile to make it permanent). On any platform, the
`database` setting in the [config file](#configuration-file) is another
permanent option that needs no environment variable.

Use a full path. A relative path such as `lifeos.db` is resolved against
whichever folder you run the command from.

Pointing `LIFEOS_DB` at a new path starts an empty database there. Your
existing data stays in the old file; LifeOS doesn't move or copy it.

### Configuration file

An optional plain-text file, `config.txt`, in the LifeOS data folder (see
the table above; `life config` prints its exact path). LifeOS only reads it;
it never creates or changes it. Example:

```text
# LifeOS settings
database = E:\LifeOSData\lifeos.db
backup_dir = E:\LifeOSBackups
```

- **Settings:** `database` (the database file) and `backup_dir` (the folder
  for `life backup` without a path, and for restore safety copies). Both are
  optional.
- **Format:** one `key = value` per line. Blank lines and lines starting
  with `#` are ignored. Quotes around a value are optional, and there are no
  escape sequences, so Windows paths are written as they are.
- **Full paths only:** relative paths are rejected.
- **Mistakes are errors, not silently ignored:** an unknown or repeated
  setting, a missing value or a relative path stops every command with
  `Invalid config file <path>: line N: ...` until it is fixed.
- **Priority:** `--db` and `LIFEOS_DB` still override `database`.

### Schema upgrades

The schema is upgraded automatically when you run a newer LifeOS version:

- **Applied in order:** migrations in `migrations/` run in sequence, and each one runs inside its own transaction.
- **Version tracking:** the number of applied migrations is stored in SQLite's `PRAGMA user_version`.
- **No data loss:** upgrades never delete data.
- **Safe with several processes:** if two `life` commands upgrade the same database at the same moment, the second waits and then skips work the first already did.
- **Newer files are refused:** a database written by a newer LifeOS build will not open, so an older build cannot damage it.
- **Other programs' databases are refused:** before applying any upgrade, LifeOS checks that the file really has the LifeOS tables and columns its recorded version implies (`user_version` alone isn't trusted). If not, for example another program's SQLite file, or one whose `user_version` happens to be 1 to 4, it is an error and the file is left byte-for-byte unchanged. This check runs only when an upgrade is pending; a file already at the current version is not upgraded, so there is nothing to protect it from.

## Commands

Run `life --help`, or `life <command> --help`, for details on any command.

Options that work with every command:

- `--db <PATH>`: use this database file (see [Database location](#database-location)).
- `-v`, `--verbose`: print diagnostic messages to stderr, such as the
  version, the config file, the database path and where it came from,
  migrations applied, and backup and restore steps. They never include task
  titles, note text or habit names. Normal output on stdout is unchanged.

Exit codes: `0` success (including a cancelled confirmation), `1` an error
reported by LifeOS (message on stderr), `2` invalid command-line usage.
If the program reading the output stops early (`life task list | head -1`),
most commands stop quietly with `0`: they print only after their change is
saved, or change nothing. `life restore` is the exception, because it prints
before it acts: if its output can't be written it stops with `1` and an
error on stderr. Before the replacement starts, that means nothing was
restored (a safety copy may already exist, and the error names it). If only
the final "Restore complete" lines can't be written, the error says the
restore completed and gives the undo command. It never exits `0` without
having restored.

### Daily overview

```powershell
life today                      # tasks, today's habits, and a summary
```

### Tasks

```powershell
life task add "Study Rust"
life task add "Pay rent" --due 2026-12-01  # optional due date
life task add "Call bank" --due tomorrow   # also: today
life task list                         # [x] = done, [ ] = pending
life task list --status pending        # or: completed, all (default)
life task list --overdue               # pending tasks whose due date has passed
life task list --due-today             # pending tasks due today
life task list --sort due              # earliest due date first
life task show 1                       # includes due date, creation and completion times
life task edit 1 "Study advanced Rust" # rename; done/pending state is kept
life task edit 1 --due 2026-12-24      # change only the due date (--due-date also works)
life task edit 1 --no-due              # remove the due date
life task done 1                       # records the completion time
life task undo 1                       # back to pending; completion time cleared
life task delete 1                     # asks for confirmation [y/N]
```

- **Due dates** are calendar days (`YYYY-MM-DD`), not times, so they never
  shift with the time zone. `today` and `tomorrow` mean your computer's
  local date. Any other format (`2026-1-5`, `01/12/2026`) is rejected with
  an explanation. Past dates are allowed; the task is simply overdue.
- **Overdue** means pending with a due date before today. Completed tasks
  are never overdue, and a task due today isn't overdue until tomorrow.
- **Lists** show the due date after the title: `(due 2026-12-01)`,
  `(due today)` or `(overdue, due 2026-11-20)`.
- **Filters:** `--status`, `--overdue` and `--due-today` are alternatives;
  combining them is a usage error. `--sort` works with all of them and puts
  tasks without a due date last.

- **`done`:** marks the task completed and records *when* (`completed_at`).
  Running it again on a done task changes nothing, so the original completion
  time is kept.
- **`undo`:** makes a done task pending again and clears its completion time,
  so it no longer counts as completed in any report. Running it on a pending
  task changes nothing. Completing the task again later records a new time.
- **`edit`:** changes the title, the due date, or both, in one step. A done
  task stays done, with the same completion time. At least one change is
  required.
- **`delete`:** shows the task and asks `Delete task 1 "Study Rust"? [y/N]`.
  Only `y` or `yes` deletes; Enter, `n` or anything else cancels. A missing
  ID is reported without asking.

All timestamps are stored in UTC and shown in your computer's local time
(`YYYY-MM-DD HH:MM`), for tasks, notes and habits alike.

#### Tasks completed before completion times were recorded

LifeOS started recording completion times in database migration 004. When
an older database is upgraded:

- **Done tasks:** they get `completed_at` copied from their `updated_at`.
  Until then, completing a task was the only change LifeOS ever made to an
  existing task, so `updated_at` is when it was completed. This is inferred
  from the data, not a separately recorded time; it is exact unless the
  database was edited outside LifeOS.
- **Pending tasks:** they keep no completion time.
- **Everything else is unchanged:** IDs, titles and done/pending states.

### Notes

```powershell
life note add "Buy milk and eggs" --title "Shopping"
life note add "My first note"   # without --title, the first line becomes the title
life note list
life note search rust           # titles and content; ignores letter case
life note show 1
life note edit 1 "Updated note content"             # keeps the current title
life note edit 1 "New content" --title "New title"
life note delete 1              # asks for confirmation [y/N]
```

`note search` lists every note whose title or content contains the text,
oldest first. When only the content matches, the matching line is shown
under the title. Letter case is ignored for English letters (A-Z); for other
alphabets the case must match. `%` and `_` are searched for literally.

### Habits

```powershell
life habit add "Reading" --description "20 pages a day"
life habit list                 # active habits only
life habit show 1               # streaks and completion rate
life habit check 1              # mark as done for today (once per day)
life habit undo 1               # remove today's check-in
life habit history 1            # every day it was done, oldest first, with streaks
life habit archive 1            # hide it and stop check-ins; history is kept
life habit unarchive 1          # make it active again, same ID and history
```

- **`check`:** records today's date. Checking in twice on the same day is
  reported (`already checked in`) and stored only once.
- **`undo`:** removes the check-in for **today** only, meaning today's date
  in your computer's local time zone, the same date `check` records.
  - Check-ins from earlier days are never removed, and other habits aren't affected.
  - If there is no check-in today, it says so (`Nothing changed.`) and exits normally, so running it twice is harmless.
  - Streaks are recalculated straight away. Undoing today keeps a streak that runs through yesterday, because the day isn't over yet.
- **`history`:** lists every check-in date in order, oldest first, after
  the total and the current and longest streaks:

  ```text
  History of "Reading", oldest first:
  Check-ins:      4
  Current streak: 4 days
  Longest streak: 4 days

    2026-11-24  Tue
    2026-11-25  Wed
    2026-11-26  Thu
    2026-11-27  Fri
  ```

  A habit without check-ins shows `"Reading" has no check-ins yet.`
- **`archive` / `unarchive`:** archiving hides a habit from the list, the
  dashboard and the statistics, and blocks `check` and `undo`. Its history
  stays untouched. `unarchive` restores the same habit (same ID, name,
  creation date and check-ins); restoring an active habit changes nothing.

### Statistics

```powershell
life stats                      # overview of tasks and habits
life stats tasks                # totals, plus tasks created and completed this week and month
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

**Default backups folder:** `backup_dir` from the [config
file](#configuration-file) if set, otherwise a `backups` folder next to the
database file being backed up. Each backup gets a timestamped name (with
`-2`, `-3`, ... added if one already exists from the same second):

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

**Looking inside a backup** without touching your real data: a backup is a
normal LifeOS database, so it can be opened with `--db`.

> **Opening a backup with `--db` (or `LIFEOS_DB`) can change it.** Every
> command, even a read-only one like `task list`, upgrades a backup made by
> an older LifeOS version to the current schema, *in place*. Any command
> that adds or edits data also writes into the backup. To keep a backup in
> its original state, open a **copy** of it:
>
> ```powershell
> Copy-Item "E:\LifeOSBackups\my-backup.db" "E:\LifeOSTest\look.db"
> life --db "E:\LifeOSTest\look.db" task list
> ```
>
> `life restore` never has this problem: it upgrades an in-memory copy and
> leaves the backup file untouched.

### Restore

```powershell
life restore "E:\LifeOSBackups\my-backup.db"
```

Restore replaces **all** current data with the backup. It runs these steps
and stops at the first problem:

1. **Check the backup** without changing it. It must exist, must not be the
   live database, must pass SQLite's `integrity_check`, must be a LifeOS
   database (an empty file or another program's database is refused), and
   must not be from a newer LifeOS version. An older backup is upgraded in
   memory, never on disk, and its references are checked.
2. **Show both databases** (tasks, notes, habits and check-ins, current
   versus backup) and ask `Replace ALL current data with this backup? [y/N]`.
   Only `y` or `yes` continues; anything else, or no input, cancels and
   changes nothing.
3. **Save the current data** as a new, verified
   `lifeos-pre-restore-YYYY-MM-DD-HH-MM-SS.db` in the backups folder. If
   that fails, the restore stops and nothing is changed.
4. **Replace the data** using SQLite's backup API, as one transaction on the
   live file. If the computer crashes or the command is killed part-way,
   SQLite rolls the file back to the old data the next time any `life`
   command opens it (this is covered by an automated test that kills a
   restore mid-copy).
5. **Check the result:** integrity check, schema version, and record counts
   must match the backup.

**Undoing a restore:** the output ends with the exact command, for example
`life restore "...\backups\lifeos-pre-restore-2026-11-27-20-15-00.db"`. If
step 4 or 5 ever fails, the error message names that safety copy too.

**If a restore was interrupted** (crash, power cut, closed window) and you
aren't sure whether it finished: the database holds either *all* the old
data or *all* the backup's data, never a mix. Run `life today` or
`life task list` to see which. If the `Saved the current data to:` line was
printed, that safety copy exists either way; restore it or the backup again
as needed. An unneeded safety copy is just an extra file you can delete.

The live file keeps its path, so `LIFEOS_DB`, `--db` and the config file
need no changes after a restore. If another `life` command is writing at the
same moment, restore waits up to 5 seconds and then stops with an error,
without changing anything.

> **Keep backups somewhere safe.** A backup on the same disk won't help if
> that disk fails or the computer is lost. Copy important backups to an
> external drive or cloud storage.

## Troubleshooting

- **"Which database am I using?"** Run `life config`. Add `--verbose` to any
  command to see the same information, plus migrations and backup steps, on
  stderr.
- **`Cannot decide where to store the LifeOS database`:** none of `--db`,
  `LIFEOS_DB`, the config file or the platform data folder variable
  (`LOCALAPPDATA` on Windows, `HOME` elsewhere) is available. Set
  `LIFEOS_DB` or pass `--db`.
- **`Invalid config file ...: line N: ...`:** fix or delete that line in
  `config.txt`. LifeOS never edits the file itself.
- **`Database schema version N is newer than this LifeOS build supports`:**
  the file was written by a newer LifeOS. Update LifeOS; the older build
  refuses to open it so it can't damage the data.
- **`not a LifeOS database`:** the path points at another program's SQLite
  file. Check `--db`, `LIFEOS_DB` and the config file.
- **`Failed to initialize database ...: file is not a database`:** the file
  is damaged or isn't SQLite. Restore a backup with `life restore`; the
  damaged file is left as it is.
- **`database is locked` or a restore saying the database is in use:**
  another `life` command (or an SQLite tool with the file open) is writing.
  LifeOS waits up to 5 seconds; close the other program and try again.
- **`Backup destination ... already exists`:** LifeOS never overwrites
  files. Choose a new name.

## How task numbers are calculated

- **Today and reporting periods** use your local calendar.
- **Completed:** a task counts as completed in a period if its completion time falls in that period, whenever it was created. Each completion counts in exactly one day, week and month.
- **Created:** it counts as created in the period that contains its creation time.
- **Pending and undone tasks** have no completion time, so they never count as completed.
- **Dashboard:** `today` shows totals for all tasks, plus *Completed today*, *Created today*, *Due today* and *Overdue*. A task created today isn't counted as completed today unless it was actually finished today. *Due today* and *Overdue* count pending tasks only.
- **Weekly and monthly reports:** they show tasks created and completed in the period, plus how many are pending right now.
- **No percentage for a period:** completed tasks may have been created before the period, so a period's completed ÷ created would be misleading and isn't shown. The all-time completion rate (`stats`, `stats tasks`) is completed ÷ total tasks.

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
- **Archived habits:** they're left out of the dashboard, the habit list and the statistics. Their history is still stored, and returns with `life habit unarchive`.

## Example

```text
> life today
================================
          LIFEOS TODAY
================================

Date: 2026-11-27 (Friday)

TASKS
--------------------------------
Total tasks:      5
Completed:        3
Pending:          2
Completed today:  3
Created today:    5
Due today:        1
Overdue:          0

HABITS
--------------------------------
Reading              [Completed]
Exercise             [Pending]

DAILY SUMMARY
--------------------------------
Tasks completed today: 3
Habits completed:      1/2 (50%)
1 habit(s) left to check in today, 2 task(s) pending.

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
src/database/       Opening SQLite, foreign keys, migrations, backup, restore
src/config.rs       Database location, platform data folders, config file
src/diagnostics.rs  The --verbose messages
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
  - They run the **real compiled `life` executable** as a separate process, the way you would from PowerShell.
  - They check its exit code, its output and the resulting database file.
  - Every command is a new process, so persistence between runs is tested too.
  - They cover every command: tasks (including due dates and filters), notes (including search and the delete confirmation, by typing answers into the process), habits, `today`, all `stats` reports, `backup`, `restore` (confirmed, cancelled and refused), `config`, `--verbose`, and database selection through `--db`, `LIFEOS_DB` and the config file.
  - Failure cases are tested on purpose: several processes creating the same new database at once, a restore killed mid-copy, a restore whose safety copy can't be written, corrupted and foreign backups, and output closed early by the reader.
- **Concurrency tests** in `src/database/connection.rs` pause one connection inside the migration code (via a test-only hook) while another migrates, to reproduce the "two processes upgrade at once" race deterministically, and release many connections at once through a barrier to check every migration runs exactly once.

How the integration tests stay isolated:

- **A private folder per test:** each test creates its own temporary folder in the system temp directory, and deletes it afterwards (even if the test fails). Tests never share a database, so they can run in parallel and in any order.
- **Every location points at that folder:** each child process gets `LIFEOS_DB` (the test database) *and* `LOCALAPPDATA`, `HOME` and `XDG_DATA_HOME` (stand-in default locations) pointing inside the test's folder. Even if `LIFEOS_DB` handling broke, a test still couldn't reach your real data or config file.
- **The test process itself is never changed:** environment variables are set only on the child process, never on the test process.

**Automated tests never use your real `%LOCALAPPDATA%\LifeOS\lifeos.db` or
`config.txt`, never create backups next to it, and never restore over it.**

The full check used before each change (and for a release build):

```powershell
cargo fmt --check
cargo check
cargo clippy -- -D warnings
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## Current limitations

- **Platforms:** only Windows has been built and tested. Linux and macOS
  support is written and its path rules are unit-tested (on Windows), but
  LifeOS has never been compiled or run on those systems.
- **File permissions (Linux/macOS):** the database and backups are created
  with your default permissions (umask), not restricted to your user. On a
  shared machine, make sure your home folder isn't readable by others, or
  `chmod 600` the files.
- **Restore timing:** a change made by *another* `life` command in the
  split second between restore saving its safety copy and replacing the
  data would be in neither. Don't run other `life` commands while a
  restore is in progress.
- **Tasks:**
  - No priorities, descriptions, tags, recurring tasks or due *times*
    (due dates are whole days).
  - Completion times for tasks done before migration 004 are inferred from `updated_at` (see [Tasks](#tasks)).
  - The database doesn't enforce that `completed` and `completed_at` agree; LifeOS always updates them together.
  - `task delete` and `restore` have no `--yes` flag. In scripts, pipe the answer in: `echo y | life task delete 1`.
- **Habits:**
  - You can only check in for today, and `undo` only removes today's check-in: there's no backfilling or removing an earlier day.
  - Habits can't be renamed or deleted (archive them instead).
- **Notes:**
  - Notes are single command-line strings. There's no editor integration.
  - Search ignores letter case only for A-Z, and has no ranking or word matching (it finds the text anywhere).
- **Backups:** there is no export, import or sync, and old backups and restore safety copies are never pruned automatically.
- **Config:** only `database` and `backup_dir` can be set. Date and time display is fixed (`YYYY-MM-DD HH:MM`, local time).
- **Time zone changes:** dates use your computer's time zone. If the time zone changes, past check-ins keep the dates they were recorded with.

## License

LifeOS is released under the [MIT License](LICENSE).
Copyright (c) 2026 Aayush Joshi.

Third-party components included in the Windows executable are listed, with
their license notices, in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
