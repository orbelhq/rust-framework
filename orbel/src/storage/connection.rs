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
use super::turns::{Turn, Turns};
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
        on_engine!(Pool => Self, database.pool(), |pool| Source::Database(Database::new(pool, database)))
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

/// The connections of a database, and what a call waits for there.
pub(super) struct Database<E: Engine> {
    pool: sqlx::Pool<E>,
    turns: Turns,
    patience: Patience,
}

impl<E: Engine> Database<E> {
    pub(super) fn new(pool: &sqlx::Pool<E>, database: &Lazy) -> Self {
        Self { pool: pool.clone(), turns: database.turns.clone(), patience: database.patience() }
    }

    /// Starts a transaction that writes. It waits for its turn first, then takes a connection: the writes that wait
    /// leave the connections to the reads.
    async fn begin(&self) -> Result<Begun<E>, StorageError> {
        let turn = if E::HAS_ONE_WRITER { Some(self.turns.next().await?) } else { None };
        let transaction = self.patience.wait(self.pool.begin_with(E::BEGIN)).await?;

        Ok(Begun { transaction, turn })
    }
}

/// A transaction, and its turn to write in a database that has one writer. Dropped, it ends before its turn does.
struct Begun<E: Engine> {
    transaction: Transaction<'static, E>,
    turn: Option<Turn>,
}

impl<E: Engine> Begun<E> {
    async fn commit(self, patience: Patience) -> Result<(), StorageError> {
        let Self { transaction, turn } = self;
        patience.wait(transaction.commit()).await?;
        drop(turn);

        Ok(())
    }
}

/// The place of a transaction that several tables share, empty once it has ended.
pub(super) struct Slot<E: Engine> {
    transaction: Arc<Mutex<Option<Begun<E>>>>,
    patience: Patience,
}

/// Where a table finds its connection.
pub(super) enum Source<E: Engine> {
    /// In the pool, for each call.
    Database(Database<E>),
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
    Begun(Begun<E>),
    /// With the transaction that the call shares. Dropped, it ends the transaction: so does a call that fails, or that
    /// the client leaves before its end.
    Shared(OwnedMutexGuard<Option<Begun<E>>>, Begun<E>),
}

impl<E: Engine> Source<E> {
    pub(super) async fn to_read(&self) -> Result<Connected<E>, StorageError> {
        match self {
            Self::Database(Database { pool, patience, .. }) => {
                Ok(Connected { taken: Taken::Alone(pool.acquire().await?), patience: *patience })
            }
            Self::Transaction(slot) => shared(slot).await,
        }
    }

    pub(super) async fn to_write(&self) -> Result<Connected<E>, StorageError> {
        match self {
            Self::Database(database) => {
                Ok(Connected { taken: Taken::Begun(database.begin().await?), patience: database.patience })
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
            Taken::Begun(begun) | Taken::Shared(_, begun) => &mut begun.transaction,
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
            Taken::Begun(begun) => begun.commit(self.patience).await?,
            Taken::Shared(mut place, begun) => *place = Some(begun),
        }

        Ok(())
    }
}

/// The transaction, that no table uses meanwhile.
pub(super) type Held<'transaction, E> = MappedMutexGuard<'transaction, Transaction<'static, E>>;

pub(super) async fn held<E: Engine>(slot: &Slot<E>) -> Result<Held<'_, E>, StorageError> {
    let begun = MutexGuard::try_map(slot.transaction.lock().await, Option::as_mut);

    begun.map(|begun| MappedMutexGuard::map(begun, |begun| &mut begun.transaction)).map_err(|_| StorageError::Finished)
}

/// Refuses a transaction that has ended.
pub(super) async fn check<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    held(slot).await.map(drop)
}

/// Starts the transaction that several tables share.
pub(super) async fn begin<E: Engine>(database: &Database<E>) -> Result<Arc<Slot<E>>, StorageError> {
    let begun = database.begin().await?;

    Ok(Arc::new(Slot { transaction: Arc::new(Mutex::new(Some(begun))), patience: database.patience }))
}

pub(super) async fn commit<E: Engine>(slot: &Slot<E>) -> Result<(), StorageError> {
    let begun = slot.transaction.lock().await.take().ok_or(StorageError::Finished)?;

    begun.commit(slot.patience).await
}
