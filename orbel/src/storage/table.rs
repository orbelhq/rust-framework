use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use super::check::Check;
use super::records::{Change, Result, missing, records};
use super::selection::Selection;
use super::{Model, Storage};
use crate::domain::Changed;

/// The rows of a model, in the table that [`Model::TABLE`] names.
///
/// A row that does not exist is [`NotFound`](crate::StoreError::NotFound), and a value that a `UNIQUE` constraint
/// keeps for another row is [`Taken`](crate::StoreError::Taken).
///
/// ```
/// use orbel::{StoreError, Model, Storage, Table, Values};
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
///     fn take_one(&mut self) -> Result<(), StoreError> {
///         if self.stock == 0 {
///             return Err(StoreError::refused("The product is out of stock."));
///         }
///
///         self.stock -= 1;
///         Ok(())
///     }
/// }
///
/// async fn restock_and_sell(storage: &Storage) -> Result<Product, StoreError> {
///     let products = Table::<Product>::new(storage);
///     // The table gives the id.
///     let product = products.create(Product { id: 0, stock: 1 }).await?;
///
///     Ok(products.change(product.id, Product::take_one).await?)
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
    /// [`NotFound`](crate::StoreError::NotFound), or when the table cannot be read.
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
    /// [`Taken`](crate::StoreError::Taken), or when the table cannot be written.
    pub async fn create(&self, model: T) -> Result<T> {
        records(self.storage.to_write()?).create(model).await
    }

    /// Changes the row of the id by a rule, and gives it back as the database stored it. No other change of the row
    /// comes between the one that the rule receives and the one that it leaves. When the rule refuses, nothing is
    /// stored. The id stays the same.
    ///
    /// The rule keeps its own error, such as the `OrderError` of a domain that knows nothing of Orbel:
    ///
    /// ```
    /// use orbel::{Changed, Model, StoreError, Table};
    /// # use orbel::Values;
    /// #
    /// # #[derive(Debug, Clone, sqlx::FromRow)]
    /// # struct Order {
    /// #     id: i64,
    /// #     paid: bool,
    /// # }
    /// #
    /// # impl Model for Order {
    /// #     type Id = i64;
    /// #
    /// #     const TABLE: &'static str = "orders";
    /// #
    /// #     fn id(&self) -> &i64 {
    /// #         &self.id
    /// #     }
    /// #
    /// #     fn values(&self) -> Values {
    /// #         vec![("paid", self.paid.into())]
    /// #     }
    /// # }
    ///
    /// #[derive(Debug)]
    /// enum OrderError {
    ///     AlreadyPaid,
    ///     Store(StoreError),
    /// }
    ///
    /// impl From<Changed<Self>> for OrderError {
    ///     fn from(error: Changed<Self>) -> Self {
    ///         match error {
    ///             Changed::Refused(refusal) => refusal,
    ///             Changed::Store(error) => Self::Store(error),
    ///         }
    ///     }
    /// }
    ///
    /// impl Order {
    ///     fn pay(&mut self) -> Result<(), OrderError> {
    ///         if self.paid {
    ///             return Err(OrderError::AlreadyPaid);
    ///         }
    ///
    ///         self.paid = true;
    ///         Ok(())
    ///     }
    /// }
    ///
    /// async fn pay(orders: &Table<Order>, id: i64) -> Result<Order, OrderError> {
    ///     Ok(orders.change(id, Order::pay).await?)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// [`Refused`](Changed::Refused) with the error of the rule, or [`Store`](Changed::Store) with
    /// [`NotFound`](crate::StoreError::NotFound), [`Taken`](crate::StoreError::Taken), or why the table cannot be
    /// written.
    pub async fn change<E: Send>(
        &self,
        id: impl Into<T::Id> + Send,
        rule: impl FnOnce(&mut T) -> std::result::Result<(), E> + Send,
    ) -> std::result::Result<T, Changed<E>> {
        let id = id.into();

        ruled(rule, async |accept| records(self.storage.to_write()?).change(id, accept).await).await
    }

    /// Deletes the row of the id, when it passes the check: `Check::default()` accepts every row.
    ///
    /// # Errors
    ///
    /// The refusal of the check, [`NotFound`](crate::StoreError::NotFound), or when the table cannot be written.
    pub async fn delete(&self, id: impl Into<T::Id> + Send, check: Check<T>) -> Result<()> {
        let id = id.into();
        let rule = |stored: &mut T| check.pass(stored);

        Ok(ruled(rule, async |accept| records(self.storage.to_write()?).delete(id, accept).await).await?)
    }
}

/// Writes a row that the rule accepts. The databases only learn whether it does, as they know no error of a domain: the
/// refusal waits here until they have answered.
async fn ruled<T, A, E: Send>(
    rule: impl FnOnce(&mut T) -> std::result::Result<(), E> + Send,
    write: impl AsyncFnOnce(Change<'_, T>) -> Result<A>,
) -> std::result::Result<A, Changed<E>> {
    let mut refusal = None;
    let accept = Box::new(|stored: &mut T| rule(stored).map_err(|error| refusal = Some(error)).is_ok());
    let written = write(accept).await;

    refusal.map_or_else(|| Ok(written?), |refusal| Err(Changed::Refused(refusal)))
}

impl<T: Model> fmt::Debug for Table<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Table").field("name", &T::TABLE).finish_non_exhaustive()
    }
}
