use anyhow::Result;

use crate::config::Paths;

/// Runs `life config`: shows the paths in use and where each came from.
/// It never opens or creates the database.
pub fn run(paths: &Paths) -> Result<()> {
    let config_file = match &paths.config_file {
        Some(file) if paths.config_file_found => file.display().to_string(),
        Some(file) => format!("{} (not created; defaults apply)", file.display()),
        None => "(none: the data folder is unknown)".to_string(),
    };
    let backup_dir = match &paths.backup_dir {
        Some(folder) => format!("{} (from config file)", folder.display()),
        None => match paths.database.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                format!(
                    "{} (next to the database)",
                    parent.join("backups").display()
                )
            }
            _ => "backups (next to the database)".to_string(),
        },
    };

    println!("Config file:    {config_file}");
    println!(
        "Database:       {} (from {})",
        paths.database.display(),
        paths.database_source
    );
    println!("Backups folder: {backup_dir}");
    println!();
    println!("Database location order: --db, LIFEOS_DB, `database` in the config file, default.");
    println!("Config file format (one setting per line, full paths only):");
    println!("  database = <path of the database file>");
    println!("  backup_dir = <folder for `life backup` and restore safety copies>");
    Ok(())
}
