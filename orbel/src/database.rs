use http::StatusCode;
use http::header::{HeaderValue, RETRY_AFTER};

use crate::problem::Problem;

/// An unexpected error of the database: a `500`, or a `503` with `Retry-After` when no connection was free in time.
///
/// An error that the client can act on, such as an email already taken, is one of the domain: check
/// [`is_unique_violation`](sqlx::error::DatabaseError::is_unique_violation) in the query that can meet it.
impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::PoolTimedOut) {
            let busy = Self::new(StatusCode::SERVICE_UNAVAILABLE, "The API is busy. Try again in a moment.");

            return busy.with_header(RETRY_AFTER, HeaderValue::from_static("1")).with_cause(error);
        }

        Self::internal(error)
    }
}
