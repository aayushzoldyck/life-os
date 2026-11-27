//! Where LifeOS keeps its files, and the optional settings file.
//!
//! Database location, highest priority first:
//! 1. `--db <PATH>` on the command line
//! 2. the `LIFEOS_DB` environment variable (ignored when empty)
//! 3. `database = <PATH>` in the config file
//! 4. the platform default: `<data folder>/lifeos.db`
//!
//! Default backups folder: `backup_dir = <PATH>` in the config file, or else
//! a `backups` folder next to the database.
//!
//! The config file is `<data folder>/config.txt`. It is optional, only ever
//! read (LifeOS never creates or changes it), and contains `key = value`
//! lines; blank lines and lines starting with `#` are ignored.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Settings read from the config file. Every setting is optional.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub database: Option<PathBuf>,
    pub backup_dir: Option<PathBuf>,
}

/// The paths a LifeOS run uses, and why.
#[derive(Debug, PartialEq, Eq)]
pub struct Paths {
    pub database: PathBuf,
    /// Which rule chose `database`, for `life config` and diagnostics.
    pub database_source: &'static str,
    /// `None`: backups go to a `backups` folder next to the database.
    pub backup_dir: Option<PathBuf>,
    /// Where the config file is looked for (it may not exist), or `None`
    /// when the platform data folder is unknown.
    pub config_file: Option<PathBuf>,
    pub config_file_found: bool,
}

/// Works out every path from the `--db` option and the real environment.
pub fn resolve(cli_database: Option<PathBuf>) -> Result<Paths> {
    resolve_with(cli_database, std::env::consts::OS, |name| {
        std::env::var_os(name)
    })
}

/// [`resolve`] with the OS name and environment passed in, so tests can
/// check every platform and case without touching the real environment.
fn resolve_with(
    cli_database: Option<PathBuf>,
    os: &str,
    env: impl Fn(&str) -> Option<OsString>,
) -> Result<Paths> {
    // An empty variable counts as unset.
    let env = |name: &str| env(name).filter(|value| !value.is_empty());

    let app_folder = data_folder(os, &env);
    let config_file = app_folder.as_ref().map(|folder| folder.join("config.txt"));
    let (settings, config_file_found) = match &config_file {
        Some(file) => match read_settings(file)? {
            Some(settings) => (settings, true),
            None => (Settings::default(), false),
        },
        None => (Settings::default(), false),
    };

    let (database, database_source) = if let Some(path) = cli_database {
        (path, "--db option")
    } else if let Some(path) = env("LIFEOS_DB") {
        (PathBuf::from(path), "LIFEOS_DB environment variable")
    } else if let Some(path) = settings.database {
        (path, "config file")
    } else if let Some(folder) = &app_folder {
        (folder.join("lifeos.db"), "default location")
    } else {
        bail!(
            "Cannot decide where to store the LifeOS database: neither LIFEOS_DB nor {} \
             is set. Set LIFEOS_DB to the full path of a database file, or use --db.",
            data_folder_variable(os)
        );
    };

    Ok(Paths {
        database,
        database_source,
        backup_dir: settings.backup_dir,
        config_file,
        config_file_found,
    })
}

/// The per-user LifeOS data folder, following each platform's convention:
///
/// - Windows: `%LOCALAPPDATA%\LifeOS`
/// - macOS: `~/Library/Application Support/LifeOS`
/// - Linux and other Unix: `$XDG_DATA_HOME/lifeos`, or `~/.local/share/lifeos`
///
/// Read from environment variables (never the current folder), so `None`
/// when they are missing.
fn data_folder(os: &str, env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let path = |name: &str| env(name).map(PathBuf::from);
    match os {
        "windows" => path("LOCALAPPDATA").map(|dir| dir.join("LifeOS")),
        "macos" => path("HOME").map(|home| home.join("Library/Application Support/LifeOS")),
        // The XDG spec says a relative XDG_DATA_HOME is invalid and must be
        // ignored. (`has_root`, not `is_absolute`, so this also holds when
        // the Linux rules are unit-tested on Windows.)
        _ => path("XDG_DATA_HOME")
            .filter(|dir| dir.has_root())
            .or_else(|| path("HOME").map(|home| home.join(".local/share")))
            .map(|dir| dir.join("lifeos")),
    }
}

/// The variable [`data_folder`] depends on, for error messages.
fn data_folder_variable(os: &str) -> &'static str {
    if os == "windows" {
        "LOCALAPPDATA"
    } else {
        "HOME"
    }
}

/// Reads the config file, or `Ok(None)` if there is none.
fn read_settings(file: &Path) -> Result<Option<Settings>> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("Failed to read config file {}", file.display()));
        }
    };
    parse_settings(&text)
        .map(Some)
        .with_context(|| format!("Invalid config file {}", file.display()))
}

/// Parses `key = value` lines. Unknown or repeated keys, empty values and
/// relative paths are errors naming the line, so a typo is never silently
/// ignored. One pair of matching quotes around a value is removed; there
/// are no escape sequences, so Windows paths can be written as they are.
fn parse_settings(text: &str) -> Result<Settings> {
    let mut settings = Settings::default();

    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = line.trim().trim_start_matches('\u{feff}'); // Notepad may add a BOM
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            bail!("line {line_number}: expected `key = value`, found `{line}`");
        };
        let key = key.trim();
        let value = unquote(value.trim());
        if value.is_empty() {
            bail!("line {line_number}: `{key}` has no value");
        }

        let slot = match key {
            "database" => &mut settings.database,
            "backup_dir" => &mut settings.backup_dir,
            _ => bail!(
                "line {line_number}: unknown setting `{key}` \
                 (known settings: database, backup_dir)"
            ),
        };
        if slot.is_some() {
            bail!("line {line_number}: `{key}` is set more than once");
        }
        let path = PathBuf::from(value);
        if !path.is_absolute() {
            bail!("line {line_number}: `{key}` must be a full path, found `{value}`");
        }
        *slot = Some(path);
    }

    Ok(settings)
}

/// Removes one pair of matching `"` or `'` quotes.
fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::TempDirectory;
    use std::collections::HashMap;

    /// An environment holding exactly the given variables.
    fn env_of(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(name, value)| (name.to_string(), OsString::from(value)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    fn resolve_on(os: &str, vars: &[(&str, &str)]) -> Result<Paths> {
        resolve_with(None, os, env_of(vars))
    }

    // ---- database path precedence (no config file present) ----

    #[test]
    fn lifeos_db_is_used_when_set() {
        let paths = resolve_on(
            "windows",
            &[
                ("LIFEOS_DB", r"E:\LifeOSData\lifeos.db"),
                ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
            ],
        )
        .unwrap();

        assert_eq!(paths.database, PathBuf::from(r"E:\LifeOSData\lifeos.db"));
        assert_eq!(paths.database_source, "LIFEOS_DB environment variable");
    }

    #[test]
    fn default_location_is_used_when_lifeos_db_is_absent_or_empty() {
        let local = std::env::temp_dir().join("lifeos-config-test-absent");
        let local = local.to_str().unwrap();

        for vars in [
            vec![("LOCALAPPDATA", local)],
            vec![("LOCALAPPDATA", local), ("LIFEOS_DB", "")],
        ] {
            let paths = resolve_on("windows", &vars).unwrap();
            assert_eq!(
                paths.database,
                Path::new(local).join("LifeOS").join("lifeos.db")
            );
            assert_eq!(paths.database_source, "default location");
        }
    }

    #[test]
    fn cli_option_beats_lifeos_db() {
        let paths = resolve_with(
            Some(PathBuf::from(r"D:\cli.db")),
            "windows",
            env_of(&[("LIFEOS_DB", r"E:\env.db")]),
        )
        .unwrap();

        assert_eq!(paths.database, PathBuf::from(r"D:\cli.db"));
        assert_eq!(paths.database_source, "--db option");
    }

    #[test]
    fn missing_locations_are_an_error_not_the_current_directory() {
        for (os, variable) in [("windows", "LOCALAPPDATA"), ("linux", "HOME")] {
            for vars in [vec![], vec![("LIFEOS_DB", ""), (variable, "")]] {
                let message = resolve_on(os, &vars)
                    .expect_err("resolution should fail")
                    .to_string();
                assert!(message.contains(&format!("neither LIFEOS_DB nor {variable} is set")));
            }
        }
    }

    // ---- platform data folders ----

    #[test]
    fn each_platform_uses_its_conventional_data_folder() {
        let folder = |os: &str, vars: &[(&str, &str)]| data_folder(os, &env_of(vars));

        assert_eq!(
            folder("windows", &[("LOCALAPPDATA", r"C:\Users\me\AppData\Local")]),
            Some(PathBuf::from(r"C:\Users\me\AppData\Local").join("LifeOS"))
        );
        assert_eq!(
            folder("macos", &[("HOME", "/Users/me")]),
            Some(PathBuf::from("/Users/me").join("Library/Application Support/LifeOS"))
        );
        assert_eq!(
            folder("linux", &[("HOME", "/home/me")]),
            Some(
                PathBuf::from("/home/me")
                    .join(".local/share")
                    .join("lifeos")
            )
        );
        assert_eq!(
            folder("linux", &[("HOME", "/home/me"), ("XDG_DATA_HOME", "/data")]),
            Some(PathBuf::from("/data").join("lifeos"))
        );
        // A relative XDG_DATA_HOME is ignored, as the XDG spec requires.
        assert_eq!(
            folder("linux", &[("HOME", "/home/me"), ("XDG_DATA_HOME", "data")]),
            Some(
                PathBuf::from("/home/me")
                    .join(".local/share")
                    .join("lifeos")
            )
        );
        // Windows ignores HOME; macOS and Linux ignore LOCALAPPDATA.
        assert_eq!(folder("windows", &[("HOME", "/home/me")]), None);
        assert_eq!(folder("linux", &[("LOCALAPPDATA", r"C:\x")]), None);
    }

    // ---- config file ----

    #[test]
    fn settings_file_is_parsed_with_comments_quotes_and_spaces() {
        let (database, backups) = if cfg!(windows) {
            (r"E:\Life OS\data.db", r"F:\Backups")
        } else {
            ("/srv/life os/data.db", "/backups")
        };
        let text = format!(
            "\u{feff}# LifeOS settings\n\n  database = \"{database}\"  \nbackup_dir='{backups}'\n"
        );

        let settings = parse_settings(&text).unwrap();

        assert_eq!(settings.database, Some(PathBuf::from(database)));
        assert_eq!(settings.backup_dir, Some(PathBuf::from(backups)));
        assert_eq!(parse_settings("").unwrap(), Settings::default());
    }

    #[test]
    fn invalid_settings_name_the_line_and_problem() {
        let absolute = if cfg!(windows) { r"C:\a.db" } else { "/a.db" };
        let cases = [
            ("just words".to_string(), "line 1: expected `key = value`"),
            (
                format!("# ok\ncolour = {absolute}"),
                "line 2: unknown setting `colour`",
            ),
            ("database =".to_string(), "line 1: `database` has no value"),
            (
                "database = \"\"".to_string(),
                "line 1: `database` has no value",
            ),
            (
                "backup_dir = backups".to_string(),
                "line 1: `backup_dir` must be a full path",
            ),
            (
                format!("database = {absolute}\ndatabase = {absolute}"),
                "line 2: `database` is set more than once",
            ),
        ];

        for (text, expected) in cases {
            let message = parse_settings(&text).unwrap_err().to_string();
            assert!(message.contains(expected), "{text:?} gave {message:?}");
        }
    }

    #[test]
    fn config_file_in_the_data_folder_ranks_below_env_and_cli() {
        let directory = TempDirectory::new("config-precedence");
        let os = std::env::consts::OS;
        let variable = if os == "windows" {
            "LOCALAPPDATA"
        } else {
            "XDG_DATA_HOME"
        };
        let vars = [(variable, directory.path().to_str().unwrap())];
        let app_folder = data_folder(os, &env_of(&vars)).unwrap();
        fs::create_dir_all(&app_folder).unwrap();
        let from_file = directory.path().join("from file.db");
        let backups = directory.path().join("my backups");
        fs::write(
            app_folder.join("config.txt"),
            format!(
                "database = {}
backup_dir = {}
",
                from_file.display(),
                backups.display()
            ),
        )
        .unwrap();

        let file_only = resolve_on(os, &vars).unwrap();
        assert_eq!(file_only.config_file, Some(app_folder.join("config.txt")));
        assert!(file_only.config_file_found);
        assert_eq!(file_only.database, from_file);
        assert_eq!(file_only.database_source, "config file");
        assert_eq!(file_only.backup_dir, Some(backups.clone()));

        let env_wins = resolve_on(os, &[vars[0], ("LIFEOS_DB", "env.db")]).unwrap();
        assert_eq!(env_wins.database, PathBuf::from("env.db"));
        // The backup folder still comes from the file.
        assert_eq!(env_wins.backup_dir, Some(backups));

        let cli_wins = resolve_with(
            Some(PathBuf::from("cli.db")),
            os,
            env_of(&[vars[0], ("LIFEOS_DB", "env.db")]),
        )
        .unwrap();
        assert_eq!(cli_wins.database, PathBuf::from("cli.db"));
    }

    #[test]
    fn missing_config_file_means_defaults_but_a_broken_one_is_an_error() {
        let directory = TempDirectory::new("config-missing");
        let file = directory.path().join("config.txt");

        assert!(read_settings(&file).unwrap().is_none());

        fs::write(&file, "nonsense").unwrap();
        let message = format!("{:#}", read_settings(&file).unwrap_err());
        assert!(message.contains("Invalid config file"));
        assert!(message.contains(&file.display().to_string()));
        assert!(message.contains("line 1"));
    }
}
