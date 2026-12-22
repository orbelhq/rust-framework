use std::fmt;
use std::sync::Arc;

use super::records::{Records, Result, records};
use super::selection::Selection;
use super::{Model, Storage};
use crate::reply;

/// The models of a type, in the table that [`Model::TABLE`] names. Its clones share the same table.
///
/// ```
/// use orbel::{Model, Paging, Storage, StorageError, Table, Values};
/// # use serde::{Deserialize, Serialize};
/// #
/// # #[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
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
    records: Arc<dyn Records<T>>,
}

impl<T: Model> Table<T> {
    /// The table of the model in the storage.
    #[must_use]
    pub fn new(storage: &Storage) -> Self {
        Self::of(records(storage))
    }

    pub(super) fn of(records: Arc<dyn Records<T>>) -> Self {
        Self { records }
    }

    /// Selects models, to read a page of them or the first one.
    pub fn select(&self) -> Selection<'_, T> {
        Selection::new(&*self.records)
    }

    /// The model of the id, `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// When the table cannot be read.
    pub async fn find(&self, id: i64) -> Result<Option<T>> {
        self.select().filter("id", Some(id)).first().await
    }

    /// Stores the model with a new id, whatever the one that it has, and gives it back.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn create(&self, model: T) -> Result<T> {
        self.records.create(model).await
    }

    /// Changes the model of the id, and gives it back; `None` when it does not exist. No other change of the table
    /// comes between the model that `update` receives and the one that it leaves. The id stays the same.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn update(&self, id: i64, update: impl FnOnce(&mut T) + Send + 'static) -> Result<Option<T>> {
        self.update_if(id, |_| Ok(()), update).await
    }

    /// Changes the model of the id as [`update`](Self::update) does, unless `allow` refuses the one that is stored. No
    /// other change comes between the two, so that a client never undoes a change that it has not seen:
    ///
    /// ```
    /// use orbel::{Model, Precondition, StorageError, Table};
    ///
    /// # async fn change<T: Model>(table: &Table<T>, precondition: Precondition) -> Result<Option<T>, StorageError> {
    /// table.update_if(7, move |stored| precondition.check(stored), |stored| { /* ... */ }).await
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`Refused`](super::StorageError::Refused) with the problem of `allow`, or when the table cannot be read or
    /// written.
    pub async fn update_if(
        &self,
        id: i64,
        allow: impl FnOnce(&T) -> reply::Result<()> + Send + 'static,
        update: impl FnOnce(&mut T) + Send + 'static,
    ) -> Result<Option<T>> {
        self.records.update(id, Box::new(allow), Box::new(update)).await
    }

    /// Deletes the model of the id, and tells whether it existed. Its id is never given to another one.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn delete(&self, id: i64) -> Result<bool> {
        self.delete_if(id, |_| Ok(())).await
    }

    /// Deletes the model of the id as [`delete`](Self::delete) does, unless `allow` refuses the one that is stored.
    ///
    /// # Errors
    ///
    /// [`Refused`](super::StorageError::Refused) with the problem of `allow`, or when the table cannot be read or
    /// written.
    pub async fn delete_if(
        &self,
        id: i64,
        allow: impl FnOnce(&T) -> reply::Result<()> + Send + 'static,
    ) -> Result<bool> {
        self.records.delete(id, Box::new(allow)).await
    }
}

impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        Self { records: Arc::clone(&self.records) }
    }
}

impl<T: Model> fmt::Debug for Table<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Table").field("name", &T::TABLE).finish_non_exhaustive()
    }
}
