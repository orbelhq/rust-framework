use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use tokio::task::spawn_blocking;

use super::Model;
use crate::file::{found, lock, replace};

/// The models by id. A deleted one stays as `null`, so that no new one takes its id, as with a key of SQL.
pub(super) type Rows<T> = BTreeMap<i64, Option<T>>;

/// Reads the models apart from the threads that answer the requests.
pub(super) async fn read<T: Model>(folder: &Arc<Path>) -> io::Result<Rows<T>> {
    let folder = Arc::clone(folder);

    spawn_blocking(move || read_file(&folder, T::TABLE)).await?
}

/// Changes the models while no one else does, in this process or another.
pub(super) async fn change<T: Model, R: Send + 'static>(
    folder: &Arc<Path>,
    change: impl FnOnce(&mut Rows<T>) -> R + Send + 'static,
) -> io::Result<R> {
    let folder = Arc::clone(folder);

    spawn_blocking(move || {
        let _held = lock(&folder, &format!("{}.lock", T::TABLE))?;
        let mut rows = read_file(&folder, T::TABLE)?;
        let changed = change(&mut rows);
        write_file(&folder, T::TABLE, &rows)?;

        Ok(changed)
    })
    .await?
}

/// Adds the model with the id after the largest one, those of the deleted models included.
pub(super) fn insert<T: Model>(rows: &mut Rows<T>, mut model: T) -> T {
    let id = rows.last_key_value().map_or(1, |(last, _)| last + 1);
    *model.id_mut() = id;
    rows.insert(id, Some(model.clone()));

    model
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
