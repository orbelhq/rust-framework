use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use tokio::task::spawn_blocking;

use super::records::{Change, Check, Result};
use super::{Model, StorageError};
use crate::file::{found, lock, replace};

/// The models by id. A deleted one stays as `null`, so that no new one takes its id, as with a key of SQL.
pub(super) type Rows<T> = BTreeMap<i64, Option<T>>;

/// Reads the models apart from the threads that answer the requests.
pub(super) async fn read<T: Model>(folder: &Arc<Path>) -> io::Result<Rows<T>> {
    let folder = Arc::clone(folder);

    spawn_blocking(move || read_file(&folder, T::TABLE)).await?
}

/// Adds the model with the id after the largest one, those of the deleted models included.
pub(super) fn insert<T: Model>(folder: &Path, mut model: T) -> Result<T> {
    let mut rows = read_file(folder, T::TABLE)?;
    let id = rows.last_key_value().map_or(1, |(last, _)| last + 1);
    *model.id_mut() = id;
    rows.insert(id, Some(model.clone()));
    write_file(folder, T::TABLE, &rows)?;

    Ok(model)
}

/// Changes the model of the id, which it keeps. The file stays as it is without such a model, or when `allow` refuses
/// it.
pub(super) fn change<T: Model>(folder: &Path, id: i64, allow: Check<T>, change: Change<T>) -> Result<Option<T>> {
    let mut rows = read_file(folder, T::TABLE)?;
    let Some(mut model) = take(&mut rows, id, allow)? else { return Ok(None) };
    change(&mut model);
    *model.id_mut() = id;
    rows.insert(id, Some(model.clone()));
    write_file(folder, T::TABLE, &rows)?;

    Ok(Some(model))
}

/// Leaves `null` in the place of the model, and tells whether there was one.
pub(super) fn remove<T: Model>(folder: &Path, id: i64, allow: Check<T>) -> Result<bool> {
    let mut rows = read_file(folder, T::TABLE)?;
    let found = take(&mut rows, id, allow)?.is_some();

    if found {
        write_file(folder, T::TABLE, &rows)?;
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
fn read_file<T: Model>(folder: &Path, table: &str) -> io::Result<Rows<T>> {
    let file = folder.join(file_name(table));
    let content = found(fs::read(&file))?.unwrap_or_else(|| b"{}".to_vec());

    serde_json::from_slice(&content).map_err(|error| damaged(&file, &error))
}

fn write_file<T: Model>(folder: &Path, table: &str, rows: &Rows<T>) -> io::Result<()> {
    replace(folder, &file_name(table), &serde_json::to_vec_pretty(rows)?)
}

fn file_name(table: &str) -> String {
    format!("{table}.json")
}

fn damaged(file: &Path, error: &serde_json::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, format!("{} does not hold these models: {error}", file.display()))
}
