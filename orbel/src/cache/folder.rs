use std::fs::{self, DirEntry};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::entry::Entry;
use crate::file::{add, found, replace};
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

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    /// The entry of the key: `None` when its file is missing or damaged. It removes nothing, so that it cannot remove
    /// what another request has just written.
    pub(super) fn read(&self, key: &str) -> io::Result<Option<Entry>> {
        read(&self.file(key))
    }

    /// Writes the entry in place of the one of the key.
    pub(super) fn write(&self, key: &str, entry: &Entry) -> io::Result<()> {
        replace(&self.0, &file_name(key), &serde_json::to_vec(entry)?)
    }

    /// Writes the entry unless the key has a file, and tells whether it did.
    pub(super) fn add(&self, key: &str, entry: &Entry) -> io::Result<bool> {
        add(&self.0, &file_name(key), &serde_json::to_vec(entry)?)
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
        self.0.join(file_name(key))
    }
}

fn file_name(key: &str) -> String {
    format!("{}.json", sha256(key))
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
