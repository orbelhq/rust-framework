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

/// Replaces several files. A full disk leaves them all as they were, since the last one is written before the first one
/// is renamed; a crash between two names does not.
pub(crate) fn replace_all(folder: &Path, files: impl IntoIterator<Item = (String, Vec<u8>)>) -> io::Result<()> {
    let written: Vec<(String, NamedTempFile)> =
        files.into_iter().map(|(name, content)| apart(folder, name, &content)).collect::<io::Result<_>>()?;

    for (name, file) in written {
        file.persist(folder.join(name))?;
    }

    Ok(())
}

fn apart(folder: &Path, name: String, content: &[u8]) -> io::Result<(String, NamedTempFile)> {
    Ok((name, written(folder, |file| file.write_all(content))?))
}

/// Writes the content as [`replace`] does, unless the file exists: of the calls made at once, by any process, one gets
/// `true`.
pub(crate) fn add(folder: &Path, name: &str, content: &[u8]) -> io::Result<bool> {
    let file = written(folder, |file| file.write_all(content))?;
    let added = file.persist_noclobber(folder.join(name)).map(|_| true);

    match added.map_err(io::Error::from) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        other => other,
    }
}

/// Copies a file, which may be on another disk, as [`replace`] writes one.
pub(crate) fn copy(source: &Path, folder: &Path, name: &str) -> io::Result<()> {
    write(folder, name, |file| io::copy(&mut File::open(source)?, file).map(drop))
}

fn write(folder: &Path, name: &str, content: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    written(folder, content)?.persist(folder.join(name))?;

    Ok(())
}

/// A temporary file of the folder with the content, flushed to the disk.
fn written(folder: &Path, content: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<NamedTempFile> {
    create(folder)?;
    let mut file = NamedTempFile::new_in(folder)?;
    content(file.as_file_mut())?;
    file.as_file().sync_all()?;

    Ok(file)
}

/// Creates an empty file in the folder, then deletes it: fails when the folder is missing and cannot be made, or takes
/// no file. It does not see a full disk.
pub(crate) fn try_write(folder: &Path) -> io::Result<()> {
    create(folder)?;

    NamedTempFile::new_in(folder)?.close()
}

/// Waits until no other holder has the lock of this name, in this process or another, and holds it until the file is
/// dropped.
pub(crate) fn lock(folder: &Path, name: &str) -> io::Result<File> {
    locked(folder, name, File::lock)
}

/// Waits until nobody has the lock of this name for itself, and holds it with the others who share it.
pub(crate) fn share(folder: &Path, name: &str) -> io::Result<File> {
    locked(folder, name, File::lock_shared)
}

fn locked(folder: &Path, name: &str, lock: fn(&File) -> io::Result<()>) -> io::Result<File> {
    create(folder)?;
    let file = File::create(folder.join(name))?;
    lock(&file)?;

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
