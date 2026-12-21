use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::{io, result};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::task::spawn_blocking;

use super::Storage;
use super::error::StorageError;
use super::rows::{Record, RowFile, Rows, next_id};
use super::selection::Selection;
use super::shape::Shape;

type Result<T> = result::Result<T, StorageError>;

/// Keeps the models `T` in the table named after them: `User` in `storage/data/users.json`.
///
/// The model is a struct that derives `Deserialize`, with an `id: i64`. What creates or changes one is a struct that
/// derives `Serialize`, such as the input of a route: a field left out with
/// `#[serde(skip_serializing_if = "Option::is_none")]` does not change.
///
/// ```
/// use orbel::{Config, Storage, Table};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Deserialize)]
/// struct User {
///     id: i64,
///     name: String,
/// }
///
/// #[derive(Serialize)]
/// struct CreateUser {
///     name: String,
/// }
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let folder = tempfile::tempdir()?;
/// # let config = Config { storage_path: folder.path().into(), ..Config::default() };
/// let users = Table::<User>::new(&Storage::new(&config));
/// let ada = users.create(&CreateUser { name: String::from("Ada") }).await?;
///
/// assert_eq!(users.find(ada.id).await?.name, "Ada");
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct Table<T> {
    file: RowFile,
    shape: Shape,
    model: PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned + Send + 'static> Table<T> {
    /// The table of the model in the storage.
    #[must_use]
    pub fn new(storage: &Storage) -> Self {
        let shape = Shape::of::<T>();

        Self { file: RowFile::new(storage.0.clone(), &shape.table()), shape, model: PhantomData }
    }

    /// The model of the id.
    ///
    /// # Errors
    ///
    /// [`StorageError::Missing`] when it does not exist, or when the table cannot be read.
    pub async fn find(&self, id: i64) -> Result<T> {
        let mut rows = self.rows().await?;
        let row = rows.remove(&id).flatten().ok_or_else(|| self.missing(id))?;

        model(id, row)
    }

    /// The models of the ids that exist, by id, in one read of the table: the authors of a page of books, for example.
    ///
    /// # Errors
    ///
    /// When the table cannot be read.
    pub async fn find_many(&self, ids: &[i64]) -> Result<BTreeMap<i64, T>> {
        let mut rows = self.rows().await?;
        let found = ids.iter().filter_map(|id| Some((*id, rows.remove(id)??)));

        found.map(|(id, row)| Ok((id, model(id, row)?))).collect()
    }

    /// Selects models, to read a page of them or the first one.
    pub const fn select(&self) -> Selection<'_, T> {
        Selection::new(self)
    }

    /// Stores a model made of the values, and gives it back with its id.
    ///
    /// # Errors
    ///
    /// When the values do not make a model, which is then not stored, or the table cannot be written.
    pub async fn create<V: Serialize + Sync>(&self, values: &V) -> Result<T> {
        let row = record(values)?;

        self.change(move |rows| {
            let id = next_id(rows);
            rows.insert(id, Some(row.clone()));
            model(id, row)
        })
        .await
    }

    /// Changes the fields of the values, and gives the model back.
    ///
    /// # Errors
    ///
    /// [`StorageError::Missing`] when it does not exist, or when the values do not fit the model, which then stays as
    /// it was, or the table cannot be written.
    pub async fn update<V: Serialize + Sync>(&self, id: i64, values: &V) -> Result<T> {
        let (missing, changes) = (self.missing(id), record(values)?);

        self.change(move |rows| {
            let row = rows.get_mut(&id).and_then(Option::as_mut).ok_or(missing)?;
            row.extend(changes);
            model(id, row.clone())
        })
        .await
    }

    /// Deletes the model. Its id is never given to another one.
    ///
    /// # Errors
    ///
    /// [`StorageError::Missing`] when it does not exist, or when the table cannot be written.
    pub async fn delete(&self, id: i64) -> Result<()> {
        let missing = self.missing(id);

        self.change(move |rows| rows.get_mut(&id).and_then(Option::take).map(drop).ok_or(missing)).await
    }

    pub(super) async fn rows(&self) -> Result<Rows> {
        let file = self.file.clone();

        spawn_blocking(move || file.read()).await.map_err(io::Error::from)?
    }

    /// Changes the rows apart from the threads that answer the requests.
    async fn change<R: Send + 'static>(
        &self,
        change: impl FnOnce(&mut Rows) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let file = self.file.clone();

        spawn_blocking(move || file.change(change)).await.map_err(io::Error::from)?
    }
}

impl<T> Table<T> {
    /// Refuses a field that the model does not have.
    pub(super) fn known(&self, field: &str) -> Result<()> {
        let unknown = || StorageError::UnknownField { model: self.shape.name, field: field.to_owned() };

        self.shape.has(field).then_some(()).ok_or_else(unknown)
    }

    const fn missing(&self, id: i64) -> StorageError {
        StorageError::Missing { model: self.shape.name, id }
    }
}

/// Its clones share the same rows.
impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        Self { file: self.file.clone(), shape: self.shape, model: PhantomData }
    }
}

/// The model of a row.
pub(super) fn model<T: DeserializeOwned>(id: i64, mut row: Record) -> Result<T> {
    row.insert(String::from("id"), id.into());

    Ok(serde_json::from_value(row.into())?)
}

/// The values as the fields of a row: the storage alone gives an id.
fn record<V: Serialize>(values: &V) -> Result<Record> {
    let mut row: Record = serde_json::from_value(serde_json::to_value(values)?)?;
    row.remove("id");

    Ok(row)
}
