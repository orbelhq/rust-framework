use std::fmt;
use std::sync::{Arc, Weak};

use sqlx::{MySql, Postgres, Sqlite};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::connection::{SharedTransaction, commit, shared};
use super::folder::Staged;
use super::records::{Result, records_within};
use super::table::Table;
use super::{Model, Storage, StorageError};
use crate::database::Database;

/// Several changes that are all stored, or none of them.
///
/// [`commit`](Self::commit) stores them. Without it, or once one of them fails, nothing is stored: the next call to a
/// table of the transaction then answers [`Finished`](StorageError::Finished). A change that its own closure refuses,
/// in [`try_update`](Table::try_update), is no failure: the transaction goes on, and can be committed without it.
///
/// ```
/// use orbel::{Model, Problem, Result, StatusCode, Storage};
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
/// #
/// # #[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
/// # struct Order {
/// #     id: i64,
/// #     product_id: i64,
/// # }
/// #
/// # impl Model for Order {
/// #     const TABLE: &'static str = "orders";
/// #
/// #     fn id_mut(&mut self) -> &mut i64 {
/// #         &mut self.id
/// #     }
/// #
/// #     fn values(&self) -> Values {
/// #         vec![("product_id", self.product_id.into())]
/// #     }
/// # }
///
/// /// Takes a product out of the stock and orders it, or neither.
/// async fn order(storage: &Storage, product_id: i64) -> Result<Order> {
///     let transaction = storage.begin().await?;
///     let products = transaction.table::<Product>();
///     // No other change of the product comes between the rule and this one.
///     let product = products.try_update(product_id, take_one).await??;
///     let product = product.ok_or_else(|| Problem::new(StatusCode::NOT_FOUND, "This product does not exist."))?;
///     let order = transaction.table().create(Order { id: 0, product_id: product.id }).await?;
///     transaction.commit().await?;
///
///     Ok(order)
/// }
///
/// fn take_one(product: &mut Product) -> Result<()> {
///     if product.stock == 0 {
///         return Err(Problem::new(StatusCode::CONFLICT, "Out of stock."));
///     }
///
///     product.stock -= 1;
///     Ok(())
/// }
/// ```
///
/// Keep it short, and use only its own tables until its end: it holds a connection, and a change outside of it can wait
/// for it, then answer `503`. A model that [`select`](Table::select) or [`find`](Table::find) gives can change before
/// the commit, unless [`try_update`](Table::try_update) checks it.
///
/// With JSON files, the changes of every table wait for the transaction. The commit replaces one file after the other:
/// a request that reads at this moment, or a crash, can find the changes of a table without those of the next one. A
/// database never does this.
pub struct Transaction(Parts);

/// What the tables of a transaction share.
pub(super) enum Parts {
    Json(Arc<Slot<Staged>>),
    Database(DatabaseParts),
}

pub(super) enum DatabaseParts {
    Sqlite(SharedTransaction<Sqlite>),
    Postgres(SharedTransaction<Postgres>),
    MySql(SharedTransaction<MySql>),
}

impl Transaction {
    pub(super) async fn begin(storage: &Storage) -> Result<Self> {
        let parts = match storage {
            Storage::Json(folder) => Parts::Json(slot(folder.begin().await?)),
            Storage::Database(database) => Parts::Database(DatabaseParts::begin(database).await?),
        };

        Ok(Self(parts))
    }

    /// The table of the model, whose changes are part of the transaction.
    #[must_use]
    pub fn table<T: Model>(&self) -> Table<T> {
        Table::of(records_within(&self.0))
    }

    /// Stores the changes.
    ///
    /// # Errors
    ///
    /// [`Finished`](StorageError::Finished) when one of the changes failed, and the error of the files or of the
    /// database when it cannot store them.
    pub async fn commit(self) -> Result<()> {
        match self.0 {
            Parts::Json(slot) => ended(&slot).await?.commit().await,
            Parts::Database(parts) => parts.commit().await,
        }
    }
}

impl DatabaseParts {
    async fn begin(database: &Database) -> Result<Self> {
        Ok(match database {
            Database::Sqlite(pool) => Self::Sqlite(shared(pool).await?),
            Database::Postgres(pool) => Self::Postgres(shared(pool).await?),
            Database::MySql(pool) => Self::MySql(shared(pool).await?),
        })
    }

    async fn commit(self) -> Result<()> {
        match self {
            Self::Sqlite(slot) => commit(&slot).await,
            Self::Postgres(slot) => commit(&slot).await,
            Self::MySql(slot) => commit(&slot).await,
        }
    }
}

impl fmt::Debug for Transaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Transaction").finish_non_exhaustive()
    }
}

/// The place of what a transaction works on, empty once it has ended. The tables only borrow it: it goes with the
/// transaction.
pub(super) type Slot<S> = Mutex<Option<S>>;

pub(super) fn slot<S>(state: S) -> Arc<Slot<S>> {
    Arc::new(Mutex::new(Some(state)))
}

/// Ends the transaction, and gives what it worked on.
pub(super) async fn ended<S>(slot: &Slot<S>) -> Result<S> {
    slot.lock().await.take().ok_or(StorageError::Finished)
}

/// What a call to a table took out of its place. Dropped, it ends the transaction: so does a call that fails, or that
/// the client leaves before its end.
#[derive(Debug)]
pub(super) struct Held<S> {
    place: OwnedMutexGuard<Option<S>>,
    pub(super) state: S,
}

impl<S> Held<S> {
    /// Waits for the other calls to the tables of the transaction.
    pub(super) async fn take(slot: &Weak<Slot<S>>) -> Result<Self> {
        let mut place = slot.upgrade().ok_or(StorageError::Finished)?.lock_owned().await;
        let state = place.take().ok_or(StorageError::Finished)?;

        Ok(Self { place, state })
    }

    /// Puts it back, for the next call.
    pub(super) fn keep(self) {
        let Self { mut place, state } = self;
        *place = Some(state);
    }
}
