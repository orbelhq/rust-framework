use std::sync::{Arc, Weak};

use sqlx::pool::PoolConnection;
use sqlx::{Pool, Transaction};

use super::engine::Engine;
use super::records::Result;
use super::transaction::{Held, Slot, ended, slot};

/// The transaction of a database, that the tables of a [`Transaction`](super::Transaction) share.
pub(super) type SharedTransaction<E> = Arc<Slot<Transaction<'static, E>>>;

/// Where a table finds its connection.
pub(super) enum Source<E: Engine> {
    /// In the pool, for each call.
    Pool(Pool<E>),
    /// In a transaction.
    Transaction(Weak<Slot<Transaction<'static, E>>>),
}

/// The connection of one call.
pub(super) enum Connected<E: Engine> {
    /// Without a transaction, to read.
    Alone(PoolConnection<E>),
    /// With a transaction of its own.
    Begun(Transaction<'static, E>),
    /// With the transaction that the call shares.
    Shared(Held<Transaction<'static, E>>),
}

impl<E: Engine> Source<E> {
    pub(super) async fn to_read(&self) -> Result<Connected<E>> {
        match self {
            Self::Pool(pool) => Ok(Connected::Alone(pool.acquire().await?)),
            Self::Transaction(slot) => Ok(Connected::Shared(Held::take(slot).await?)),
        }
    }

    pub(super) async fn to_write(&self) -> Result<Connected<E>> {
        match self {
            Self::Pool(pool) => Ok(Connected::Begun(pool.begin_with(E::BEGIN).await?)),
            Self::Transaction(slot) => Ok(Connected::Shared(Held::take(slot).await?)),
        }
    }
}

impl<E: Engine> Connected<E> {
    pub(super) fn connection(&mut self) -> &mut E::Connection {
        match self {
            Self::Alone(connection) => connection,
            Self::Begun(transaction) => transaction,
            Self::Shared(held) => &mut held.state,
        }
    }

    /// Ends a call that succeeded: commits its own transaction, or leaves the shared one to the next call.
    pub(super) async fn finish(self) -> Result<()> {
        match self {
            Self::Alone(_) => {}
            Self::Begun(transaction) => transaction.commit().await?,
            Self::Shared(held) => held.keep(),
        }

        Ok(())
    }
}

/// Starts the transaction that several tables share.
pub(super) async fn shared<E: Engine>(pool: &Pool<E>) -> Result<SharedTransaction<E>> {
    Ok(slot(pool.begin_with(E::BEGIN).await?))
}

pub(super) async fn commit<E: Engine>(shared: &Slot<Transaction<'static, E>>) -> Result<()> {
    Ok(ended(shared).await?.commit().await?)
}
