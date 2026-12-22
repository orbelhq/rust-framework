use std::error::Error;
use std::{fmt, io};

use http::StatusCode;
use sqlx::error::ErrorKind;

use crate::problem::Problem;

/// Why a table cannot answer: a missing model is no error, but `None`.
///
/// Its [`Problem`] is a `409` for a conflict, a `503` when no connection was free in time, and a `500` otherwise.
#[derive(Debug)]
pub enum StorageError {
    /// A constraint of the database refuses the change, such as an email that another request has just taken.
    Conflict(sqlx::Error),
    /// The model has no such column to filter or to sort by. A JSON table without a model cannot tell it.
    UnknownColumn {
        /// The name of the table.
        table: &'static str,
        /// The name of the column.
        column: &'static str,
    },
    /// The file of the table cannot be read or written, or holds something else than its models.
    File(io::Error),
    /// The database has no valid address, cannot be reached, or refuses the query.
    Database(sqlx::Error),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownColumn { table, column } => write!(formatter, "the table `{table}` has no column `{column}`"),
            Self::File(error) => error.fmt(formatter),
            Self::Conflict(error) | Self::Database(error) => error.fmt(formatter),
        }
    }
}

impl Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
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
            StorageError::Conflict(error) => {
                Self::new(StatusCode::CONFLICT, "The data conflicts with what is stored.").with_cause(error)
            }
            StorageError::Database(error) => error.into(),
            other => Self::internal(other),
        }
    }
}
