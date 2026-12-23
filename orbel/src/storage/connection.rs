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

use super::engine::Engine;
use super::{StorageError, records};
use crate::database::Pool;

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
    pub(super) fn to(pool: &Pool) -> Self {
        match pool {
            #[cfg(feature = "sqlite")]
            Pool::Sqlite(pool) => Self::Sqlite(Source::Pool(pool.clone())),
            #[cfg(feature = "postgres")]
            Pool::Postgres(pool) => Self::Postgres(Source::Pool(pool.clone())),
            #[cfg(feature = "mysql")]
            Pool::MySql(pool) => Self::MySql(Source::Pool(pool.clone())),
        }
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
        match place {
            #[cfg(feature = "sqlite")]
            Place::Sqlite(slot) => Self::Sqlite(Source::Transaction(slot)),
            #[cfg(feature = "postgres")]
            Place::Postgres(slot) => Self::Postgres(Source::Transaction(slot)),
            #[cfg(feature = "mysql")]
            Place::MySql(slot) => Self::MySql(Source::Transaction(slot)),
        }
    }
}

/// The place of a transaction that several tables share, empty once it has ended.
pub(super) type Slot<E> = Mutex<Option<Transaction<'static, E>>>;

/// Where a table finds its connection.
pub(super) enum Source<E: Engine> {
    /// In the pool, for each call.
    Pool(sqlx::Pool<E>),
    /// In a transaction.
    Transaction(Weak<Slot<E>>),
}

/// The connection of one call.
pub(super) enum Connected<E: Engine> {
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
            Self::Pool(pool) => Ok(Connected::Alone(pool.acquire().await?)),
            Self::Transaction(slot) => shared(slot).await,
        }
    }

    pub(super) async fn to_write(&self) -> Result<Connected<E>, StorageError> {
        match self {
            Self::Pool(pool) => Ok(Connected::Begun(pool.begin_with(E::BEGIN).await?)),
            Self::Transaction(slot) => shared(slot).await,
        }
    }
}

/// Waits for the other calls to the tables of the transaction, then takes it out of its place.
async fn shared<E: Engine>(slot: &Weak<Slot<E>>) -> Result<Connected<E>, StorageError> {
    let mut place = slot.upgrade().ok_or(StorageError::Finished)?.lock_owned().await;
    let transaction = place.take().ok_or(StorageError::Finished)?;

    Ok(Connected::Shared(place, transaction))
}

impl<E: Engine> Connected<E> {
    pub(super) fn connection(&mut self) -> &mut E::Connection {
        match self {
            Self::Alone(connection) => connection,
            Self::Begun(transaction) | Self::Shared(_, transaction) => transaction,
        }
    }

    /// Ends a call that succeeded: commits its own transaction, or leaves the shared one to the next call.
    pub(super) async fn finish<T: Send>(self, answer: T) -> records::Result<T> {
        self.end().await?;

        Ok(answer)
    }

    pub(super) async fn end(self) -> Result<(), StorageError> {
        match self {
            Self::Alone(_) => {}
            Self::Begun(transaction) => transaction.commit().await?,
            Self::Shared(mut place, transaction) => *place = Some(transaction),
        }

        Ok(())
    }
}

/// The transaction, that no table uses meanwhile.
pub(super) type Held<'transaction, E> = MappedMutexGuard<'transaction, Transaction<'static, E>>;

pub(super) async fn held<E: Engine>(slot: &Slot<E>) -> Result<Held<'_, E>, StorageError> {
    MutexGuard::try_map(slot.lock().await, Option::as_mut).map_err(|_empty| StorageError::Finished)
}

/// Refuses a transaction that has ended.
pub(super) async fn check<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    held(slot).await.map(drop)
}

/// Starts the transaction that several tables share.
pub(super) async fn begin<E: Engine>(pool: &sqlx::Pool<E>) -> Result<Arc<Slot<E>>, StorageError> {
    Ok(Arc::new(Mutex::new(Some(pool.begin_with(E::BEGIN).await?))))
}

pub(super) async fn commit<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    let transaction = slot.lock().await.take().ok_or(StorageError::Finished)?;

    Ok(transaction.commit().await?)
}
