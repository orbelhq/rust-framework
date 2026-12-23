use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use super::check::Check;
use super::records::{Result, missing, records};
use super::selection::Selection;
use super::{Model, Storage};

/// The rows of a model, in the table that [`Model::TABLE`] names.
///
/// A row that does not exist is [`NotFound`](crate::DomainError::NotFound), and a value that a `UNIQUE` constraint
/// keeps for another row is [`Taken`](crate::DomainError::Taken).
///
/// ```
/// use orbel::{DomainError, Model, Storage, Table, Values};
///
/// #[derive(Debug, Clone, sqlx::FromRow)]
/// struct Product {
///     id: i64,
///     stock: i64,
/// }
/// #
/// # impl Model for Product {
/// #     type Id = i64;
/// #
/// #     const TABLE: &'static str = "products";
/// #
/// #     fn id(&self) -> &i64 {
/// #         &self.id
/// #     }
/// #
/// #     fn values(&self) -> Values {
/// #         vec![("stock", self.stock.into())]
/// #     }
/// # }
///
/// impl Product {
///     fn take_one(&mut self) -> Result<(), DomainError> {
///         if self.stock == 0 {
///             return Err(DomainError::refused("The product is out of stock."));
///         }
///
///         self.stock -= 1;
///         Ok(())
///     }
/// }
///
/// async fn restock_and_sell(storage: &Storage) -> Result<Product, DomainError> {
///     let products = Table::<Product>::new(storage);
///     // The table gives the id.
///     let product = products.create(Product { id: 0, stock: 1 }).await?;
///
///     products.change(product.id, Product::take_one).await
/// }
/// ```
#[derive(Clone)]
pub struct Table<T> {
    storage: Storage,
    model: PhantomData<fn() -> T>,
}

impl<T: Model> Table<T> {
    /// The table of the model in the storage: that of the API, or that of a [`Transaction`](crate::Transaction).
    #[must_use]
    pub fn new(storage: &Storage) -> Self {
        Self { storage: storage.clone(), model: PhantomData }
    }

    /// Selects rows, to read a page of them or the first one.
    pub fn select(&self) -> Selection<T> {
        Selection::new(&self.storage)
    }

    /// The row of the id.
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::DomainError::NotFound), or when the table cannot be read.
    pub async fn find(&self, id: impl Into<T::Id> + Send) -> Result<T> {
        let id = id.into();
        let found = self.select().filter("id", Some(id.clone())).first().await?;

        found.ok_or_else(|| missing::<T>(&id))
    }

    /// The rows of the ids that exist, by id, in one read: the authors of a page of books.
    ///
    /// # Errors
    ///
    /// When the table cannot be read.
    pub async fn find_many(&self, ids: impl IntoIterator<Item: Into<T::Id>> + Send) -> Result<HashMap<T::Id, T>> {
        records(&self.storage).find(ids.into_iter().map(Into::into).collect()).await
    }

    /// Stores the model, and gives it back as the database stored it: with a new id when the database increments it,
    /// whatever the one that the model has, or else with its own.
    ///
    /// # Errors
    ///
    /// [`Taken`](crate::DomainError::Taken), or when the table cannot be written.
    pub async fn create(&self, model: T) -> Result<T> {
        records(&self.storage).create(model).await
    }

    /// Changes the row of the id by a rule, and gives it back as the database stored it. No other change of the row
    /// comes between the one that the rule receives and the one that it leaves. When the rule refuses, nothing is
    /// stored. The id stays the same.
    ///
    /// # Errors
    ///
    /// The refusal of the rule, [`NotFound`](crate::DomainError::NotFound), [`Taken`](crate::DomainError::Taken), or
    /// when the table cannot be written.
    pub async fn change(
        &self,
        id: impl Into<T::Id> + Send,
        rule: impl FnOnce(&mut T) -> Result<()> + Send,
    ) -> Result<T> {
        records(&self.storage).change(id.into(), Box::new(rule)).await
    }

    /// Deletes the row of the id, when it passes the check: `Check::default()` accepts every row.
    ///
    /// # Errors
    ///
    /// The refusal of the check, [`NotFound`](crate::DomainError::NotFound), or when the table cannot be written.
    pub async fn delete(&self, id: impl Into<T::Id> + Send, check: Check<T>) -> Result<()> {
        records(&self.storage).delete(id.into(), Box::new(|stored| check.pass(stored))).await
    }
}

impl<T: Model> fmt::Debug for Table<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Table").field("name", &T::TABLE).finish_non_exhaustive()
    }
}
