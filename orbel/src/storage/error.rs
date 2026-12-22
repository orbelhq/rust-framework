use std::error::Error;
use std::{fmt, io};

use crate::problem::Problem;

/// Why a table cannot answer. A [`Problem`] of it is a `500`: a missing model is no error, but `None`.
#[derive(Debug)]
pub enum StorageError {
    /// The model has no such column to filter or to sort by. A JSON table without a model cannot tell it.
    UnknownColumn {
        /// The name of the table.
        table: &'static str,
        /// The name of the column.
        column: &'static str,
    },
    /// The file of the table cannot be read or written, or holds something else than its models.
    File(io::Error),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownColumn { table, column } => write!(formatter, "the table `{table}` has no column `{column}`"),
            Self::File(error) => error.fmt(formatter),
        }
    }
}

impl Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

impl From<StorageError> for Problem {
    fn from(error: StorageError) -> Self {
        Self::internal(error)
    }
}
