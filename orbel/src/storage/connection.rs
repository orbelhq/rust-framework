use std::sync::{Arc, Weak};

#[cfg(feature = "mysql")]
use sqlx::MySql;
#[cfg(feature = "postgres")]
use sqlx::Postgres;
#[cfg(feature = "sqlite")]
use sqlx::Sqlite;
use sqlx::Transaction;
use sqlx::pool::PoolConnection;
use tokio::sync::{MappedMutexGuard, Mutex, MutexGuard, OwnedMutexGuard};

use super::engine::{Engine, on_engine};
use super::{Lazy, StorageError, records};
use crate::database::{Patience, Pool};

/// The way from the tables to their database.
pub(super) enum Link {
    #[cfg(feature = "sqlite")]
    Sqlite(Source<Sqlite>),
    #[cfg(feature = "postgres")]
    Postgres(Source<Postgres>),
    #[cfg(feature = "mysql")]
    MySql(Source<MySql>),
}

impl Link {
    pub(super) fn to(database: &Lazy) -> Self {
        on_engine!(Pool => Self, database.pool(), |pool| Source::Pool(pool.clone(), database.patience()))
    }
}

/// The way to the place of a transaction, which owns it: the tables end with it.
#[derive(Clone)]
pub(super) enum Place {
    #[cfg(feature = "sqlite")]
    Sqlite(Weak<Slot<Sqlite>>),
    #[cfg(feature = "postgres")]
    Postgres(Weak<Slot<Postgres>>),
    #[cfg(feature = "mysql")]
    MySql(Weak<Slot<MySql>>),
}

impl From<Place> for Link {
    fn from(place: Place) -> Self {
        on_engine!(Place => Self, place, |slot| Source::Transaction(slot))
    }
}

/// The place of a transaction that several tables share, empty once it has ended.
pub(super) struct Slot<E: Engine> {
    transaction: Arc<Mutex<Option<Transaction<'static, E>>>>,
    patience: Patience,
}

/// Where a table finds its connection.
pub(super) enum Source<E: Engine> {
    /// In the pool, for each call.
    Pool(sqlx::Pool<E>, Patience),
    /// In a transaction.
    Transaction(Weak<Slot<E>>),
}

/// The connection of one call.
pub(super) struct Connected<E: Engine> {
    taken: Taken<E>,
    /// How long each of its statements waits for its answer.
    pub(super) patience: Patience,
}

/// Where the connection of a call comes from.
enum Taken<E: Engine> {
    /// Without a transaction, to read.
    Alone(PoolConnection<E>),
    /// With a transaction of its own.
    Begun(Transaction<'static, E>),
    /// With the transaction that the call shares. Dropped, it ends the transaction: so does a call that fails, or that
    /// the client leaves before its end.
    Shared(OwnedMutexGuard<Option<Transaction<'static, E>>>, Transaction<'static, E>),
}

impl<E: Engine> Source<E> {
    pub(super) async fn to_read(&self) -> Result<Connected<E>, StorageError> {
        match self {
            Self::Pool(pool, patience) => {
                Ok(Connected { taken: Taken::Alone(pool.acquire().await?), patience: *patience })
            }
            Self::Transaction(slot) => shared(slot).await,
        }
    }

    pub(super) async fn to_write(&self) -> Result<Connected<E>, StorageError> {
        match self {
            Self::Pool(pool, patience) => {
                let begun = patience.wait(pool.begin_with(E::BEGIN)).await?;

                Ok(Connected { taken: Taken::Begun(begun), patience: *patience })
            }
            Self::Transaction(slot) => shared(slot).await,
        }
    }
}

/// Waits for the other calls to the tables of the transaction, then takes it out of its place.
async fn shared<E: Engine>(slot: &Weak<Slot<E>>) -> Result<Connected<E>, StorageError> {
    let slot = slot.upgrade().ok_or(StorageError::Finished)?;
    let mut place = Arc::clone(&slot.transaction).lock_owned().await;
    let transaction = place.take().ok_or(StorageError::Finished)?;

    Ok(Connected { taken: Taken::Shared(place, transaction), patience: slot.patience })
}

impl<E: Engine> Connected<E> {
    pub(super) fn connection(&mut self) -> &mut E::Connection {
        match &mut self.taken {
            Taken::Alone(connection) => connection,
            Taken::Begun(transaction) | Taken::Shared(_, transaction) => transaction,
        }
    }

    /// Ends a call that succeeded: commits its own transaction, or leaves the shared one to the next call.
    pub(super) async fn finish<T: Send>(self, answer: T) -> records::Result<T> {
        self.end().await?;

        Ok(answer)
    }

    pub(super) async fn end(self) -> Result<(), StorageError> {
        match self.taken {
            Taken::Alone(_) => {}
            Taken::Begun(transaction) => self.patience.wait(transaction.commit()).await?,
            Taken::Shared(mut place, transaction) => *place = Some(transaction),
        }

        Ok(())
    }
}

/// The transaction, that no table uses meanwhile.
pub(super) type Held<'transaction, E> = MappedMutexGuard<'transaction, Transaction<'static, E>>;

pub(super) async fn held<E: Engine>(slot: &Slot<E>) -> Result<Held<'_, E>, StorageError> {
    MutexGuard::try_map(slot.transaction.lock().await, Option::as_mut).map_err(|_empty| StorageError::Finished)
}

/// Refuses a transaction that has ended.
pub(super) async fn check<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    held(slot).await.map(drop)
}

/// Starts the transaction that several tables share.
pub(super) async fn begin<E: Engine>(pool: &sqlx::Pool<E>, patience: Patience) -> Result<Arc<Slot<E>>, StorageError> {
    let begun = patience.wait(pool.begin_with(E::BEGIN)).await?;

    Ok(Arc::new(Slot { transaction: Arc::new(Mutex::new(Some(begun))), patience }))
}

pub(super) async fn commit<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    let transaction = slot.transaction.lock().await.take().ok_or(StorageError::Finished)?;

    Ok(slot.patience.wait(transaction.commit()).await?)
}
