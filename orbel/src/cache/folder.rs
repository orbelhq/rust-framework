use std::fs::{self, DirBuilder, DirEntry};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::NamedTempFile;

use super::entry::Entry;
use crate::token::sha256;

/// The digits of a SHA-256, before the extension of a file.
const NAME_LENGTH: usize = 64;

/// The files of a cache, each named by the SHA-256 of its key, so that any key is a safe name.
#[derive(Debug, Clone)]
pub(super) struct Folder(Arc<Path>);

impl Folder {
    pub(super) fn new(path: PathBuf) -> Self {
        Self(path.into())
    }

    /// The entry of the key: `None` when its file is missing or damaged. It removes nothing, so that it cannot remove
    /// what another request has just written.
    pub(super) fn read(&self, key: &str) -> io::Result<Option<Entry>> {
        read(&self.file(key))
    }

    /// Writes the entry apart, then renames its file: a reader never sees half of it.
    pub(super) fn write(&self, key: &str, entry: &Entry) -> io::Result<()> {
        create(&self.0)?;
        let mut file = NamedTempFile::new_in(&self.0)?;
        file.write_all(&serde_json::to_vec(entry)?)?;
        file.as_file().sync_all()?;
        file.persist(self.file(key))?;

        Ok(())
    }

    pub(super) fn remove(&self, key: &str) -> io::Result<()> {
        remove(&self.file(key))
    }

    /// Removes every entry.
    pub(super) fn clear(&self) -> io::Result<()> {
        self.remove_all(|_| true)
    }

    /// Removes the expired and damaged entries.
    pub(super) fn prune(&self) -> io::Result<()> {
        self.remove_all(|entry| !entry.is_some_and(Entry::is_live))
    }

    /// Removes the entries that `selects` picks, `None` for a damaged one. Any other file stays, so that a wrong
    /// `CACHE_PATH` loses nothing.
    fn remove_all(&self, selects: impl Fn(Option<&Entry>) -> bool) -> io::Result<()> {
        for file in found(fs::read_dir(&self.0))?.into_iter().flatten() {
            remove_selected(&file?, &selects)?;
        }

        Ok(())
    }

    fn file(&self, key: &str) -> PathBuf {
        self.0.join(sha256(key)).with_extension("json")
    }
}

/// Creates the folder, for the user of the API alone.
fn create(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);

    builder.recursive(true).create(folder)
}

fn read(file: &Path) -> io::Result<Option<Entry>> {
    let content = found(fs::read(file))?;

    Ok(content.and_then(|content| serde_json::from_slice(&content).ok()))
}

fn remove(file: &Path) -> io::Result<()> {
    found(fs::remove_file(file)).map(Option::unwrap_or_default)
}

fn remove_selected(file: &DirEntry, selects: impl Fn(Option<&Entry>) -> bool) -> io::Result<()> {
    let path = file.path();

    if is_entry(&path) && selects(read(&path)?.as_ref()) { remove(&path) } else { Ok(()) }
}

/// Tells whether the cache wrote the file.
fn is_entry(path: &Path) -> bool {
    let named = path.file_stem().and_then(|name| name.to_str()).is_some_and(is_hash);

    named && path.extension().is_some_and(|extension| extension == "json")
}

fn is_hash(name: &str) -> bool {
    name.len() == NAME_LENGTH && name.bytes().all(|digit| digit.is_ascii_hexdigit())
}

/// The result, `None` for a file or a folder that does not exist.
fn found<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}
