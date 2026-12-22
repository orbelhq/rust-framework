//! The files that the API writes: each one is replaced whole.

use std::fs::{DirBuilder, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use tempfile::NamedTempFile;

/// Writes the content apart, then renames its file: a reader never sees half of it, even after a crash. Only the user
/// of the API can read the file, and its folder, which is created when it is missing.
pub(crate) fn replace(folder: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    write(folder, name, |file| file.write_all(content))
}

/// Copies a file, which may be on another disk, as [`replace`] writes one.
pub(crate) fn copy(source: &Path, folder: &Path, name: &str) -> io::Result<()> {
    write(folder, name, |file| io::copy(&mut File::open(source)?, file).map(drop))
}

fn write(folder: &Path, name: &str, content: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    create(folder)?;
    let mut file = NamedTempFile::new_in(folder)?;
    content(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(folder.join(name))?;

    Ok(())
}

/// Waits until no other holder has the lock of this name, in this process or another, and holds it until the file is
/// dropped.
pub(crate) fn lock(folder: &Path, name: &str) -> io::Result<File> {
    create(folder)?;
    let file = File::create(folder.join(name))?;
    file.lock()?;

    Ok(file)
}

fn create(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);

    builder.recursive(true).create(folder)
}

/// The result, `None` for a file or a folder that does not exist.
pub(crate) fn found<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}
