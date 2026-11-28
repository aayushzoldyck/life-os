# Changelog

All notable changes to LifeOS are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.2.0] - Unreleased

### Added

- Windows x86-64 standalone executable: release builds for
  `x86_64-pc-windows-msvc` link the C runtime statically (configured in
  `.cargo/config.toml`), so `life.exe` does not need the Microsoft Visual C++
  Redistributable to be installed.
- MIT license (`LICENSE`) and package metadata in `Cargo.toml`
  (`description`, `license`, `repository`).
- `THIRD-PARTY-NOTICES.txt` with the license notices of the third-party
  components included in the Windows executable.
- This changelog.

### Changed

- Windows distribution preparation. The Windows installer and release
  package are not part of this version yet. Installing LifeOS still requires
  building it from source with Rust.

No changes to commands, application behavior or the database schema.

## [0.1.0]

Initial release.

- **Tasks:** add, list, show, edit, mark done, undo and delete (with
  confirmation); optional due dates; filters for status, overdue and due
  today; sorting by due date.
- **Notes:** add (with optional title), list, search, show, edit and delete
  (with confirmation).
- **Habits:** add (with optional description), list, show, daily check-in,
  undo today's check-in, history, archive and unarchive; current and longest
  streak, total days and completion rate.
- **Dashboard and stats:** `life today` overview; task and habit statistics,
  weekly and monthly reports.
- **Backup and restore:** `life backup` writes a verified copy of the
  database; `life restore` checks a backup, asks for confirmation and saves a
  safety copy before replacing the database.
- **Configuration:** `--db` option, `LIFEOS_DB` environment variable and an
  optional config file; `life config` shows the settings in use; `--verbose`
  diagnostics.
- **Storage:** a single local SQLite file with automatic, in-order schema
  migrations. Databases from newer LifeOS versions and from other programs
  are refused.
