use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use super::check::Check;
use super::records::{Result, records};
use super::selection::Selection;
use super::{Model, Storage};
use crate::domain::DomainError;

/// The rows of a model, in the table that [`Model::TABLE`] names.
///
/// A row that does not exist is [`DomainError::NotFound`], and a value that a `UNIQUE` constraint keeps for another row
/// is [`DomainError::Taken`].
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
/// #     const TABLE: &'static str = "products";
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
    /// [`DomainError::NotFound`], or when the table cannot be read.
    pub async fn find(&self, id: i64) -> Result<T> {
        let found = self.select().filter("id", Some(id)).first().await?;

        found.ok_or(DomainError::NotFound { table: T::TABLE, id })
    }

    /// The rows of the ids that exist, by id, in one read: the authors of a page of books.
    ///
    /// # Errors
    ///
    /// When the table cannot be read.
    pub async fn find_many(&self, ids: impl IntoIterator<Item = i64> + Send) -> Result<HashMap<i64, T>> {
        records(&self.storage).find(ids.into_iter().collect()).await
    }

    /// Stores the model with a new id, whatever the one that it has, and gives it back as the database stored it.
    ///
    /// # Errors
    ///
    /// [`DomainError::Taken`], or when the table cannot be written.
    pub async fn create(&self, model: T) -> Result<T> {
        records(&self.storage).create(model).await
    }

    /// Changes the row of the id by a rule, and gives it back as the database stored it. No other change of the row
    /// comes between the one that the rule receives and the one that it leaves. When the rule refuses, nothing is
    /// stored. The id stays the same.
    ///
    /// # Errors
    ///
    /// The refusal of the rule, [`DomainError::NotFound`], [`DomainError::Taken`], or when the table cannot be written.
    pub async fn change(&self, id: i64, rule: impl FnOnce(&mut T) -> Result<()> + Send) -> Result<T> {
        records(&self.storage).change(id, Box::new(rule)).await
    }

    /// Deletes the row of the id, when it passes the check: `Check::default()` accepts every row.
    ///
    /// # Errors
    ///
    /// The refusal of the check, [`DomainError::NotFound`], or when the table cannot be written.
    pub async fn delete(&self, id: i64, check: Check<T>) -> Result<()> {
        records(&self.storage).delete(id, Box::new(|stored| check.pass(stored))).await
    }
}

impl<T: Model> fmt::Debug for Table<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Table").field("name", &T::TABLE).finish_non_exhaustive()
    }
}
