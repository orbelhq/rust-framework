use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::{fs, result};

use serde_json::{Map, Value};

use super::error::StorageError;
use crate::file::{found, replace};

type Result<T> = result::Result<T, StorageError>;

/// The fields of a row, without its id.
pub(super) type Record = Map<String, Value>;

/// The rows by id. A deleted one stays as `null`, so that no new row takes its id, as with a key of SQL.
pub(super) type Rows = BTreeMap<i64, Option<Record>>;

/// Held while a table changes, whatever its storage: two changes at once never lose one of them.
static CHANGING: Mutex<()> = Mutex::new(());

/// The JSON file of a table. It is read whole: O(n) in the number of rows for each call.
#[derive(Debug, Clone)]
pub(super) struct RowFile {
    folder: Arc<Path>,
    name: Arc<str>,
}

impl RowFile {
    pub(super) fn new(folder: Arc<Path>, table: &str) -> Self {
        Self { folder, name: format!("{table}.json").into() }
    }

    /// The rows, none when the file does not exist yet.
    pub(super) fn read(&self) -> Result<Rows> {
        let path = self.folder.join(&*self.name);
        let content = found(fs::read(&path))?.unwrap_or_else(|| b"{}".to_vec());
        let rows = serde_json::from_slice(&content);

        rows.map_err(|error| damaged(&path, &error).into())
    }

    /// Changes the rows, and writes them unless `change` fails.
    pub(super) fn change<T>(&self, change: impl FnOnce(&mut Rows) -> Result<T>) -> Result<T> {
        let _changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut rows = self.read()?;
        let changed = change(&mut rows)?;
        replace(&self.folder, &self.name, &serde_json::to_vec_pretty(&rows)?)?;

        Ok(changed)
    }
}

fn damaged(path: &Path, error: &serde_json::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, format!("{} is not a table: {error}", path.display()))
}

/// The id after the largest one, those of the deleted rows included.
pub(super) fn next_id(rows: &Rows) -> i64 {
    rows.last_key_value().map_or(1, |(id, _)| id + 1)
}
