use std::fmt;
use std::marker::PhantomData;
use std::result;

use super::error::StorageError;
use super::rows::{change, insert, read};
use super::selection::Selection;
use super::{Model, Storage};

type Result<T> = result::Result<T, StorageError>;

/// The models of a type, in the table that [`Model::TABLE`] names. Its clones share the same table.
///
/// ```
/// use orbel::{Model, Paging, Storage, StorageError, Table, Values};
/// # use serde::{Deserialize, Serialize};
/// #
/// # #[derive(Debug, Clone, Serialize, Deserialize)]
/// # struct User {
/// #     id: i64,
/// #     name: String,
/// # }
/// #
/// # impl Model for User {
/// #     const TABLE: &'static str = "users";
/// #
/// #     fn id_mut(&mut self) -> &mut i64 {
/// #         &mut self.id
/// #     }
/// #
/// #     fn values(&self) -> Values {
/// #         vec![("name", self.name.clone().into())]
/// #     }
/// # }
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let folder = tempfile::tempdir()?;
/// # let storage = Storage::json(folder.path());
/// let users = Table::<User>::new(&storage);
/// // The table replaces the id with a new one.
/// let ada = users.create(User { id: 0, name: String::from("Ada") }).await?;
/// users.update(ada.id, |user| user.name.push_str(" Lovelace")).await?;
///
/// let found = users.select().filter("name", Some("Ada Lovelace")).first().await?;
/// assert_eq!(found.map(|user| user.id), Some(ada.id));
/// # Ok(())
/// # }
/// ```
pub struct Table<T> {
    storage: Storage,
    model: PhantomData<fn() -> T>,
}

impl<T: Model> Table<T> {
    /// The table of the model in the storage.
    #[must_use]
    pub fn new(storage: &Storage) -> Self {
        Self { storage: storage.clone(), model: PhantomData }
    }

    /// Selects models, to read a page of them or the first one.
    pub const fn select(&self) -> Selection<'_, T> {
        Selection::new(&self.storage)
    }

    /// The model of the id, `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// When the table cannot be read.
    pub async fn find(&self, id: i64) -> Result<Option<T>> {
        Ok(read(&self.storage.0).await?.remove(&id).flatten())
    }

    /// Stores the model with a new id, whatever the one that it has, and gives it back.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn create(&self, model: T) -> Result<T> {
        Ok(change(&self.storage.0, |rows| insert(rows, model)).await?)
    }

    /// Changes the model of the id, and gives it back; `None` when it does not exist. No other change of the table
    /// comes between the model that `update` receives and the one that it leaves. The id stays the same.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn update(&self, id: i64, update: impl FnOnce(&mut T) + Send + 'static) -> Result<Option<T>> {
        let changed = change(&self.storage.0, move |rows| {
            let model = rows.get_mut(&id)?.as_mut()?;
            update(model);
            *model.id_mut() = id;

            Some(model.clone())
        });

        Ok(changed.await?)
    }

    /// Deletes the model of the id, and tells whether it existed. Its id is never given to another one.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn delete(&self, id: i64) -> Result<bool> {
        let deleted = change::<T, _>(&self.storage.0, move |rows| rows.get_mut(&id).and_then(Option::take).is_some());

        Ok(deleted.await?)
    }
}

impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        Self { storage: self.storage.clone(), model: PhantomData }
    }
}

impl<T: Model> fmt::Debug for Table<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Table").field("name", &T::TABLE).field("storage", &self.storage).finish()
    }
}
