use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use crate::output::Failure;

/// A file of the project, by its path from the root, and its code.
pub(crate) type Source = (String, String);

pub(crate) fn read(folder: &Path, path: &str) -> Result<String, Failure> {
    fs::read_to_string(folder.join(path)).map_err(|error| Failure::new(format!("{path}: {error}.")))
}

pub(crate) fn write(folder: &Path, (path, code): &Source) -> Result<(), Failure> {
    let path = folder.join(path);
    fs::create_dir_all(path.parent().unwrap_or(folder))?;

    Ok(fs::write(path, code)?)
}

/// Lays the code out as the project asks.
pub(crate) fn format(folder: &Path) -> Result<(), Failure> {
    cargo(folder, &["fmt"])
}

/// Runs cargo in the project.
pub(crate) fn cargo(folder: &Path, line: &[&str]) -> Result<(), Failure> {
    let Output { status, stderr, .. } = Command::new("cargo").args(line).current_dir(folder).output()?;

    if status.success() {
        return Ok(());
    }

    Err(Failure::new(format!("`cargo {}` failed: {}", line.join(" "), String::from_utf8_lossy(&stderr))))
}
