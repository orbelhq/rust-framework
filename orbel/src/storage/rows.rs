use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use serde_json::Value as Json;
use tokio::task::spawn_blocking;

use super::json::json;
use super::records::{Change, Check, Result};
use super::{Model, StorageError};
use crate::file::{found, lock, replace};

/// The models by id. A deleted one stays as `null`, so that no new one takes its id, as with a key of SQL.
pub(super) type Rows<T> = BTreeMap<i64, Option<T>>;

/// The size of the largest file of a table, in bytes: each call reads it whole.
const MAX_SIZE: usize = 8 * 1024 * 1024;

/// Adds the model with the id after the largest one, those of the deleted models included.
pub(super) fn insert<T: Model>(folder: &Path, mut model: T) -> Result<T> {
    let rows = read(folder)?;
    let id = rows.last_key_value().map_or(1, |(last, _)| last + 1);
    *model.id_mut() = id;
    keep(folder, rows, id, model)
}

/// Changes the model of the id, which it keeps. The file stays as it is without such a model, or when `allow` refuses
/// it.
pub(super) fn change<T: Model>(folder: &Path, id: i64, allow: Check<T>, change: Change<T>) -> Result<Option<T>> {
    let mut rows = read(folder)?;
    let Some(mut model) = take(&mut rows, id, allow)? else { return Ok(None) };
    change(&mut model);
    *model.id_mut() = id;

    keep(folder, rows, id, model).map(Some)
}

/// Writes the model with the others, unless it takes the unique value of another one, or makes the file too large.
fn keep<T: Model>(folder: &Path, mut rows: Rows<T>, id: i64, model: T) -> Result<T> {
    check_unique(&rows, &model)?;
    rows.insert(id, Some(model.clone()));
    let content = serde_json::to_vec_pretty(&rows).map_err(io::Error::from)?;

    if content.len() > MAX_SIZE {
        return Err(StorageError::Full { table: T::TABLE });
    }

    replace(folder, &file_name(T::TABLE), &content)?;
    Ok(model)
}

/// Refuses a model that shares the value of a unique column with one of the rows: O(n) in their number.
fn check_unique<T: Model>(rows: &Rows<T>, model: &T) -> Result<()> {
    T::UNIQUE.iter().try_for_each(|column| check_free(rows, column, &value_of(model, column)?))
}

fn check_free<T: Model>(rows: &Rows<T>, column: &'static str, value: &Json) -> Result<()> {
    let shared = |other| value_of(other, column).ok().as_ref() == Some(value);
    let taken = !value.is_null() && rows.values().flatten().any(shared);

    if taken { Err(StorageError::taken(T::TABLE, column)) } else { Ok(()) }
}

/// The value of the column in JSON, `null` when it is missing.
fn value_of<T: Model>(model: &T, column: &'static str) -> Result<Json> {
    let found = model.values().into_iter().find(|(name, _)| *name == column);

    found.map(|(_, value)| json(value)).ok_or(StorageError::UnknownColumn { table: T::TABLE, column })
}

/// Leaves `null` in the place of the model, and tells whether there was one.
pub(super) fn remove<T: Model>(folder: &Path, id: i64, allow: Check<T>) -> Result<bool> {
    let mut rows = read(folder)?;
    let found = take(&mut rows, id, allow)?.is_some();

    if found {
        // It has no limit of size, so that a table that is full can always lose a model.
        let content = serde_json::to_vec_pretty(&rows).map_err(io::Error::from)?;
        replace(folder, &file_name(T::TABLE), &content)?;
    }

    Ok(found)
}

/// Takes the model of the id out of its place, where `null` stays, unless `allow` refuses it.
fn take<T>(rows: &mut Rows<T>, id: i64, allow: Check<T>) -> Result<Option<T>> {
    let found = rows.get_mut(&id).and_then(Option::take);
    found.as_ref().map_or(Ok(()), allow).map_err(StorageError::Refused)?;

    Ok(found)
}

/// Does the work on the file of a table while no one else does, in this process or another.
pub(super) async fn locked<T: Model, R: Send + 'static>(
    folder: &Arc<Path>,
    work: impl FnOnce(&Path) -> Result<R> + Send + 'static,
) -> Result<R> {
    let folder = Arc::clone(folder);
    let locked = move || {
        let _held = lock(&folder, &format!("{}.lock", T::TABLE))?;

        work(&folder)
    };

    spawn_blocking(locked).await.map_err(io::Error::from)?
}

/// The models of the file, none when it does not exist yet.
pub(super) fn read<T: Model>(folder: &Path) -> io::Result<Rows<T>> {
    let file = folder.join(file_name(T::TABLE));
    let content = found(fs::read(&file))?.unwrap_or_else(|| b"{}".to_vec());

    serde_json::from_slice(&content).map_err(|error| damaged(&file, &error))
}

fn file_name(table: &str) -> String {
    format!("{table}.json")
}

fn damaged(file: &Path, error: &serde_json::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, format!("{} does not hold these models: {error}", file.display()))
}
