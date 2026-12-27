use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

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

/// Writes a file that is not there yet: of the commands that create one file at once, one alone writes it.
pub(crate) fn create(folder: &Path, (path, code): &Source) -> Result<(), Failure> {
    let file = folder.join(path);
    fs::create_dir_all(file.parent().unwrap_or(folder))?;
    let refused = |error: io::Error| Failure::new(format!("{path}: {error}."));

    File::create_new(file).and_then(|mut new| new.write_all(code.as_bytes())).map_err(refused)
}

/// Lays the code out as the project asks.
pub(crate) fn format(folder: &Path) -> Result<(), Failure> {
    let done = Command::new("cargo").arg("fmt").current_dir(folder).output()?;

    if done.status.success() {
        return Ok(());
    }

    Err(Failure::new(format!("`cargo fmt` failed: {}", String::from_utf8_lossy(&done.stderr))))
}
