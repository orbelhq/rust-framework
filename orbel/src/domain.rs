use std::borrow::Cow;
use std::io;

use http::StatusCode;
use serde_json::json;

use crate::problem::Problem;
use crate::storage::StorageError;

/// Why a use case fails, without a word of HTTP: a model, a service and a [`Table`](crate::Table) return it.
///
/// A handler lets it through with `?`, and the API answers with the status that each case names.
///
/// ```
/// use orbel::DomainError;
///
/// struct User {
///     active: bool,
/// }
///
/// impl User {
///     fn deactivate(&mut self) -> Result<(), DomainError> {
///         if !self.active {
///             return Err(DomainError::refused("The user is already deactivated."));
///         }
///
///         self.active = false;
///         Ok(())
///     }
/// }
///
/// let mut user = User { active: true };
/// assert!(user.deactivate().is_ok());
/// assert!(matches!(user.deactivate(), Err(DomainError::Refused(_))));
/// ```
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DomainError {
    /// A business rule refuses what is asked: `409`, with this sentence for the client.
    #[error("{0}")]
    Refused(Cow<'static, str>),
    /// The table has no row of this id: `404`.
    #[error("Nothing in {table} has the id {id}.")]
    NotFound {
        /// The name of the table.
        table: &'static str,
        /// The id that was asked.
        id: String,
    },
    /// Another row has this value, which a `UNIQUE` constraint keeps for one: `422`, under the name of the field.
    #[error("The {0} field is already taken.")]
    Taken(&'static str),
    /// The request names another version of the row than the stored one: `412`.
    #[error("{0}")]
    Outdated(&'static str),
    /// A file of the cache or of the uploads cannot be read or written: `500`.
    #[error(transparent)]
    File(#[from] io::Error),
    /// The database refuses or does not answer.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl DomainError {
    /// The refusal of a business rule, in a sentence for the client.
    #[must_use]
    pub fn refused(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Refused(reason.into())
    }
}

impl From<sqlx::Error> for DomainError {
    fn from(error: sqlx::Error) -> Self {
        StorageError::from(error).into()
    }
}

impl From<DomainError> for Problem {
    fn from(error: DomainError) -> Self {
        match error {
            DomainError::File(error) => error.into(),
            DomainError::Storage(error) => error.into(),
            refusal => refused(&refusal),
        }
    }
}

/// The answer to what the client can correct, in the sentence of the error.
fn refused(refusal: &DomainError) -> Problem {
    let status = match refusal {
        DomainError::Taken(field) => return invalid(field, &refusal.to_string()),
        DomainError::NotFound { .. } => StatusCode::NOT_FOUND,
        DomainError::Outdated(_) => StatusCode::PRECONDITION_FAILED,
        _ => StatusCode::CONFLICT,
    };

    Problem::new(status, refusal.to_string())
}

/// The same answer as a field that breaks a rule of its input.
fn invalid(field: &str, sentence: &str) -> Problem {
    Problem::invalid(json!({ field: [sentence] }))
}
