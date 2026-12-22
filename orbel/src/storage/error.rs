use std::io;

use http::StatusCode;
use sqlx::error::ErrorKind;
use thiserror::Error;

use crate::problem::Problem;

/// Why a table cannot answer: a missing model is no error, but `None`.
///
/// Its [`Problem`] is a `409` for a conflict, that of the check that refused a change, a `503` when no connection
/// was free in time, and a `500` otherwise.
#[derive(Debug, Error)]
pub enum StorageError {
    /// A constraint of the database refuses the change, such as an email that another request has just taken.
    #[error(transparent)]
    Conflict(sqlx::Error),
    /// The check of [`Table::update_if`](super::Table::update_if) or [`Table::delete_if`](super::Table::delete_if)
    /// refused the stored model, for this reason: nothing changed.
    #[error(transparent)]
    Refused(Problem),
    /// The model has no such column to filter or to sort by. A JSON table without a model cannot tell it.
    #[error("the table `{table}` has no column `{column}`")]
    UnknownColumn {
        /// The name of the table.
        table: &'static str,
        /// The name of the column.
        column: &'static str,
    },
    /// The file of the table cannot be read or written, or holds something else than its models.
    #[error(transparent)]
    File(#[from] io::Error),
    /// The database has no valid address, cannot be reached, or refuses the query.
    #[error(transparent)]
    Database(sqlx::Error),
}

impl From<sqlx::Error> for StorageError {
    fn from(error: sqlx::Error) -> Self {
        let refused = error.as_database_error().is_some_and(|error| !matches!(error.kind(), ErrorKind::Other));

        if refused { Self::Conflict(error) } else { Self::Database(error) }
    }
}

impl From<StorageError> for Problem {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Refused(problem) => problem,
            StorageError::Database(error) => error.into(),
            other => unwritten(other),
        }
    }
}

/// The answer to a conflict, or to an error of the files or of the code.
fn unwritten(error: StorageError) -> Problem {
    if matches!(error, StorageError::Conflict(_)) {
        return Problem::new(StatusCode::CONFLICT, "The data conflicts with what is stored.").with_cause(error);
    }

    Problem::internal(error)
}
