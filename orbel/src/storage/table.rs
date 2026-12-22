use std::sync::Arc;
use std::{fmt, result};

use tokio::sync::oneshot::{Receiver, Sender, channel};

use super::records::{Change, Records, Result, records};
use super::selection::Selection;
use super::{Model, Storage};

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
    /// comes between the model that `change` receives and the one that it leaves. The id stays the same.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn update(&self, id: i64, change: impl FnOnce(&mut T) + Send + 'static) -> Result<Option<T>> {
        let change = |stored: &mut T| {
            change(stored);
            true
        };

        self.records.update(id, Box::new(change)).await
    }

    /// Changes the model of the id as [`update`](Self::update) does, unless `change` refuses: its error is the inner
    /// one, and nothing is stored. A rule of the model keeps its own error, which knows nothing of the storage:
    ///
    /// ```
    /// use orbel::{Model, StorageError, Table};
    /// # use orbel::Values;
    /// # use serde::{Deserialize, Serialize};
    /// #
    /// # #[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
    /// # struct Product {
    /// #     id: i64,
    /// #     stock: i64,
    /// # }
    /// #
    /// # impl Model for Product {
    /// #     const TABLE: &'static str = "products";
    /// #
    /// #     fn id_mut(&mut self) -> &mut i64 {
    /// #         &mut self.id
    /// #     }
    /// #
    /// #     fn values(&self) -> Values {
    /// #         vec![("stock", self.stock.into())]
    /// #     }
    /// # }
    ///
    /// #[derive(Debug, thiserror::Error)]
    /// #[error("the product is out of stock")]
    /// struct OutOfStock;
    ///
    /// impl Product {
    ///     fn take_one(&mut self) -> Result<(), OutOfStock> {
    ///         if self.stock == 0 {
    ///             return Err(OutOfStock);
    ///         }
    ///
    ///         self.stock -= 1;
    ///         Ok(())
    ///     }
    /// }
    ///
    /// #[derive(Debug, thiserror::Error)]
    /// enum SaleError {
    ///     #[error(transparent)]
    ///     OutOfStock(#[from] OutOfStock),
    ///     #[error(transparent)]
    ///     Storage(#[from] StorageError),
    /// }
    ///
    /// async fn sell(products: &Table<Product>, id: i64) -> Result<Option<Product>, SaleError> {
    ///     Ok(products.try_update(id, Product::take_one).await??)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written; the inner one is that of `change`.
    pub async fn try_update<E: Send + 'static>(
        &self,
        id: i64,
        change: impl FnOnce(&mut T) -> result::Result<(), E> + Send + 'static,
    ) -> Result<result::Result<Option<T>, E>> {
        let (change, refused) = refusable(change);
        let updated = self.records.update(id, change).await?;

        Ok(unless_refused(refused, updated))
    }

    /// Deletes the model of the id, and tells whether it existed. Its id is never given to another one.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written.
    pub async fn delete(&self, id: i64) -> Result<bool> {
        self.records.delete(id, Box::new(|_| true)).await
    }

    /// Deletes the model of the id as [`delete`](Self::delete) does, unless `allow` refuses the one that is stored: its
    /// error is the inner one, and nothing is deleted.
    ///
    /// # Errors
    ///
    /// When the table cannot be read or written; the inner one is that of `allow`.
    pub async fn try_delete<E: Send + 'static>(
        &self,
        id: i64,
        allow: impl FnOnce(&T) -> result::Result<(), E> + Send + 'static,
    ) -> Result<result::Result<bool, E>> {
        let (change, refused) = refusable(|stored: &mut T| allow(stored));
        let deleted = self.records.delete(id, change).await?;

        Ok(unless_refused(refused, deleted))
    }
}

/// The change for the storage, which knows no error but its own, and where the one of `change` arrives.
fn refusable<T, E: Send + 'static>(
    change: impl FnOnce(&mut T) -> result::Result<(), E> + Send + 'static,
) -> (Change<T>, Receiver<E>) {
    let (refusal, refused) = channel();

    (Box::new(move |stored| accepted(change(stored), refusal)), refused)
}

/// Tells whether the change went well, and sends the error otherwise, unless the caller has left.
fn accepted<E>(changed: result::Result<(), E>, refusal: Sender<E>) -> bool {
    match changed {
        Ok(()) => true,
        Err(error) => {
            drop(refusal.send(error));
            false
        }
    }
}

fn unless_refused<A, E>(mut refused: Receiver<E>, answer: A) -> result::Result<A, E> {
    refused.try_recv().map_or(Ok(answer), Err)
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
