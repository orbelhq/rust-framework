use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::time::timeout;

use super::StorageError;

/// How long a write waits for those before it: as long as `SQLite` then waits for the writers of other processes.
const LONGEST: Duration = Duration::from_secs(5);

/// The writes of a database that takes one at a time, in the order in which they came.
///
/// The lock of `SQLite` keeps no order: a write that waits for it asks again now and then, and those that come later
/// can go before it for seconds.
#[derive(Clone)]
pub(super) struct Turns(Arc<Semaphore>);

/// The right to write, that the next write takes once it is dropped.
pub(super) struct Turn(Arc<Semaphore>);

impl Turns {
    pub(super) fn new() -> Self {
        Self(Arc::new(Semaphore::new(1)))
    }

    /// Waits for the writes that came before.
    pub(super) async fn next(&self) -> Result<Turn, StorageError> {
        let Ok(Ok(permit)) = timeout(LONGEST, self.0.acquire()).await else {
            return Err(StorageError::Unavailable("another write holds the database for too long".into()));
        };

        // The turn gives it back.
        permit.forget();
        Ok(Turn(Arc::clone(&self.0)))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.add_permits(1);
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use tokio::time::Instant;

    use super::{LONGEST, Turns};
    use crate::problem::Problem;
    use crate::storage::StorageError;

    #[tokio::test(start_paused = true)]
    async fn asks_to_retry_a_write_that_waited_too_long() -> Result<(), StorageError> {
        let (turns, start) = (Turns::new(), Instant::now());
        let held = turns.next().await?;
        let refused = turns.next().await.map(drop).map_err(Problem::from);

        assert_eq!(refused.err().map(|problem| problem.status()), Some(StatusCode::SERVICE_UNAVAILABLE));
        assert_eq!(start.elapsed().as_secs(), LONGEST.as_secs());
        drop(held);
        turns.next().await.map(drop)
    }
}
