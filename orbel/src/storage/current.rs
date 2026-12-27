//! The transaction of an idempotent route, that every table of the API joins while the handler runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Lazy;
use super::connection::Place;

tokio::task_local! {
    /// The transaction of the request that this task answers.
    static CURRENT: Current;
}

#[derive(Clone)]
pub(super) struct Current {
    /// The database that the transaction is of: the tables of another one do not join it.
    pub(super) database: Arc<Lazy>,
    pub(super) place: Place,
    pub(super) undone: Undone,
}

/// Whether a part of a transaction was left without a commit: nothing of it is stored then.
#[derive(Clone, Default)]
pub(super) struct Undone(Arc<AtomicBool>);

/// A part of a transaction that joined another one. Dropped before its commit, it undoes them both.
pub(super) struct Part {
    pub(super) whole: Undone,
    pub(super) is_committed: bool,
}

impl Current {
    /// The transaction that a table of this database joins, if there is one.
    pub(super) fn of(database: &Arc<Lazy>) -> Option<Self> {
        let current = CURRENT.try_with(Self::clone).ok();

        current.filter(|current| Arc::ptr_eq(&current.database, database))
    }

    /// Runs the work, whose tables join the transaction.
    pub(super) async fn scope<T>(self, work: impl Future<Output = T>) -> T {
        CURRENT.scope(self, work).await
    }
}

impl Undone {
    pub(super) fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        self.whole.0.fetch_or(!self.is_committed, Ordering::AcqRel);
    }
}
