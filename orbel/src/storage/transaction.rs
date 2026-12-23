use std::fmt;
use std::sync::Arc;

#[cfg(feature = "mysql")]
use sqlx::MySql;
#[cfg(feature = "postgres")]
use sqlx::Postgres;
#[cfg(feature = "sqlite")]
use sqlx::Sqlite;

use super::connection::{Held, Place, Slot, begin, check, commit, held};
use super::current::{Current, Part, Undone};
use super::{Lazy, Storage, StorageError};
use crate::database::Pool;

/// Several changes that are all stored, or none of them.
///
/// The services and the tables made from its [`storage`](Self::storage) work in it. [`commit`](Self::commit) stores
/// their changes. Without it, or once the database refuses one of them, nothing is stored: the next call to a table of
/// the transaction then answers [`Finished`](StorageError::Finished). The refusal of a business rule, in
/// [`Table::change`](crate::Table::change), is no failure of the transaction, which can be committed without it.
///
/// ```
/// use orbel::{StoreError, Model, Storage, Table, Values};
///
/// #[derive(Debug, Clone, sqlx::FromRow)]
/// struct Product {
///     id: i64,
///     stock: i64,
/// }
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
/// #
/// # #[derive(Debug, Clone, sqlx::FromRow)]
/// # struct Order {
/// #     id: i64,
/// #     product_id: i64,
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
/// #         vec![("product_id", self.product_id.into())]
/// #     }
/// # }
///
/// /// Takes a product out of the stock and orders it, or neither.
/// async fn order(storage: &Storage, product_id: i64) -> Result<Order, StoreError> {
///     let transaction = storage.begin().await?;
///     Table::new(transaction.storage()).change(product_id, Product::take_one).await?;
///     let order = Table::new(transaction.storage()).create(Order { id: 0, product_id }).await?;
///     transaction.commit().await?;
///
///     Ok(order)
/// }
/// ```
///
/// Keep it short, and use only its own tables until its end: it holds a connection, and a change outside of it can wait
/// for it, then answer `503`. A model that [`select`](crate::Table::select) or [`find`](crate::Table::find) gives can
/// change before the commit, unless [`change`](crate::Table::change) checks it.
pub struct Transaction {
    parts: Parts,
    storage: Storage,
    undone: Undone,
    /// What tells the transaction that this one joined how it ended.
    part: Option<Part>,
    database: Arc<Lazy>,
}

/// The connection of a [`Transaction`], of the type that sqlx gives it for the database.
#[derive(Debug)]
pub enum Connection<'transaction> {
    /// To a file of `SQLite`.
    #[cfg(feature = "sqlite")]
    Sqlite(Held<'transaction, Sqlite>),
    /// To a server of `PostgreSQL`.
    #[cfg(feature = "postgres")]
    Postgres(Held<'transaction, Postgres>),
    /// To a server of `MySQL`.
    #[cfg(feature = "mysql")]
    MySql(Held<'transaction, MySql>),
}

/// The transaction itself, in its place.
enum Parts {
    #[cfg(feature = "sqlite")]
    Sqlite(Arc<Slot<Sqlite>>),
    #[cfg(feature = "postgres")]
    Postgres(Arc<Slot<Postgres>>),
    #[cfg(feature = "mysql")]
    MySql(Arc<Slot<MySql>>),
}

impl Parts {
    async fn begin(pool: &Pool) -> Result<Self, StorageError> {
        Ok(match pool {
            #[cfg(feature = "sqlite")]
            Pool::Sqlite(pool) => Self::Sqlite(begin(pool).await?),
            #[cfg(feature = "postgres")]
            Pool::Postgres(pool) => Self::Postgres(begin(pool).await?),
            #[cfg(feature = "mysql")]
            Pool::MySql(pool) => Self::MySql(begin(pool).await?),
        })
    }

    /// The transaction in its place, unless it has ended.
    fn at(place: &Place) -> Option<Self> {
        match place {
            #[cfg(feature = "sqlite")]
            Place::Sqlite(slot) => slot.upgrade().map(Self::Sqlite),
            #[cfg(feature = "postgres")]
            Place::Postgres(slot) => slot.upgrade().map(Self::Postgres),
            #[cfg(feature = "mysql")]
            Place::MySql(slot) => slot.upgrade().map(Self::MySql),
        }
    }

    /// Refuses a transaction that has ended.
    async fn check(&self) -> Result<(), StorageError> {
        match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(slot) => check(slot).await,
            #[cfg(feature = "postgres")]
            Self::Postgres(slot) => check(slot).await,
            #[cfg(feature = "mysql")]
            Self::MySql(slot) => check(slot).await,
        }
    }

    async fn commit(&self) -> Result<(), StorageError> {
        match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(slot) => commit(slot).await,
            #[cfg(feature = "postgres")]
            Self::Postgres(slot) => commit(slot).await,
            #[cfg(feature = "mysql")]
            Self::MySql(slot) => commit(slot).await,
        }
    }

    fn place(&self) -> Place {
        match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(slot) => Place::Sqlite(Arc::downgrade(slot)),
            #[cfg(feature = "postgres")]
            Self::Postgres(slot) => Place::Postgres(Arc::downgrade(slot)),
            #[cfg(feature = "mysql")]
            Self::MySql(slot) => Place::MySql(Arc::downgrade(slot)),
        }
    }
}

impl Transaction {
    pub(super) async fn begin(database: &Arc<Lazy>) -> Result<Self, StorageError> {
        let parts = Parts::begin(database.pool()).await?;
        let storage = Storage::within(parts.place());

        Ok(Self { parts, storage, undone: Undone::default(), part: None, database: Arc::clone(database) })
    }

    /// A part of the transaction of the request.
    pub(super) fn join(Current { database, place, undone }: Current) -> Result<Self, StorageError> {
        let parts = Parts::at(&place).ok_or(StorageError::Finished)?;
        let part = Part { whole: undone.clone(), is_committed: false };

        Ok(Self { parts, storage: Storage::within(place), undone, part: Some(part), database })
    }

    /// Runs the work, where every table of the database joins the transaction.
    pub(crate) async fn around<T>(&self, work: impl Future<Output = T>) -> T {
        let current =
            Current { database: Arc::clone(&self.database), place: self.parts.place(), undone: self.undone.clone() };

        current.scope(work).await
    }

    /// The tables of the transaction, for the services and the tables that change together.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The connection of the transaction, for a query that a [`Table`](crate::Table) cannot write. The tables wait
    /// until it is dropped. It has a case for each database whose feature is enabled, here the three.
    ///
    /// ```
    /// use orbel::{Connection, StoreError, StorageError, Transaction};
    ///
    /// async fn empty_the_stock(transaction: &Transaction) -> Result<(), StoreError> {
    ///     let sql = "UPDATE products SET stock = 0";
    ///
    ///     match transaction.connection().await? {
    ///         Connection::Sqlite(mut one) => sqlx::query(sql).execute(&mut **one).await.map(drop),
    ///         Connection::Postgres(mut one) => sqlx::query(sql).execute(&mut **one).await.map(drop),
    ///         Connection::MySql(mut one) => sqlx::query(sql).execute(&mut **one).await.map(drop),
    ///     }
    ///     .map_err(|error| StorageError::from(error).into())
    /// }
    /// ```
    ///
    /// Do not commit after a query that fails: `PostgreSQL` then stores nothing, and does not say so.
    ///
    /// # Errors
    ///
    /// [`Finished`](StorageError::Finished) when the database refused one of the changes of its tables.
    pub async fn connection(&self) -> Result<Connection<'_>, StorageError> {
        Ok(match &self.parts {
            #[cfg(feature = "sqlite")]
            Parts::Sqlite(slot) => Connection::Sqlite(held(slot).await?),
            #[cfg(feature = "postgres")]
            Parts::Postgres(slot) => Connection::Postgres(held(slot).await?),
            #[cfg(feature = "mysql")]
            Parts::MySql(slot) => Connection::MySql(held(slot).await?),
        })
    }

    /// Stores the changes.
    ///
    /// # Errors
    ///
    /// [`Finished`](StorageError::Finished) when the database refused one of the changes, and its error when it cannot
    /// store them.
    pub async fn commit(self) -> Result<(), StorageError> {
        if self.undone.is_set() {
            return Err(StorageError::Finished);
        }

        let Some(mut part) = self.part else { return self.parts.commit().await };
        self.parts.check().await?;
        part.is_committed = true;

        Ok(())
    }
}

impl fmt::Debug for Transaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Transaction").finish_non_exhaustive()
    }
}
