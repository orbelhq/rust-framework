use std::error::Error;
use std::{fmt, io};

use http::StatusCode;

use crate::problem::Problem;

/// Why a table cannot answer. As a [`Problem`], a missing model is a `404`, anything else a `500`.
#[derive(Debug)]
pub enum StorageError {
    /// No model has this id.
    Missing {
        /// The name of the model, such as `User`.
        model: &'static str,
        /// The id that was asked for.
        id: i64,
    },
    /// The model has no such field to filter or to sort by.
    UnknownField {
        /// The name of the model.
        model: &'static str,
        /// The name of the field.
        field: String,
    },
    /// The values do not make a model, or its table cannot be read or written.
    Failed(io::Error),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { model, id } => write!(formatter, "{model} {id} does not exist"),
            Self::UnknownField { model, field } => write!(formatter, "{model} has no field `{field}`"),
            Self::Failed(error) => write!(formatter, "the table cannot be used: {error}"),
        }
    }
}

impl Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(error: serde_json::Error) -> Self {
        Self::Failed(error.into())
    }
}

impl From<StorageError> for Problem {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Missing { .. } => Self::new(StatusCode::NOT_FOUND, format!("{error}.")),
            _ => Self::internal(error),
        }
    }
}
