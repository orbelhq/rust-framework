use std::io;

use thiserror::Error as ThisError;
use tower_sessions_core::session_store::Error;

/// The error of a store that the servers share, such as a database or Redis, and that does not answer.
#[derive(Debug, ThisError)]
#[error(transparent)]
struct Outage(Error);

/// The error of a store, marked as an outage when it is one: files that cannot be read are not.
pub(super) fn failure(error: Error, is_shared: bool) -> io::Error {
    match error {
        Error::Backend(_) if is_shared => io::Error::other(Outage(error)),
        other => io::Error::other(other),
    }
}

/// Tells whether the error is that of a store of sessions that does not answer.
pub(crate) fn is_outage(error: &io::Error) -> bool {
    matches!(error.get_ref(), Some(cause) if cause.is::<Outage>())
}
