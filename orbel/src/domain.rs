use std::borrow::Cow;
use std::io;

use http::StatusCode;
use serde_json::json;

use crate::problem::Problem;
use crate::storage::StorageError;

/// Why a use case fails, without a word of HTTP: a model, a service and a [`Table`](crate::Table) return it.
///
/// A handler lets it through with `?`, and the API answers with the status that each case names. A domain in layers has
/// an error of its own instead, which imports nothing of Orbel. [`StorageError`] is only what the database answers.
///
/// ```
/// use orbel::StoreError;
///
/// struct User {
///     active: bool,
/// }
///
/// impl User {
///     fn deactivate(&mut self) -> Result<(), StoreError> {
///         if !self.active {
///             return Err(StoreError::refused("The user is already deactivated."));
///         }
///
///         self.active = false;
///         Ok(())
///     }
/// }
///
/// let mut user = User { active: true };
/// assert!(user.deactivate().is_ok());
/// assert!(matches!(user.deactivate(), Err(StoreError::Refused(_))));
/// ```
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A business rule refuses what is asked: `409`, with this sentence for the client.
    #[error("{0}")]
    Refused(Cow<'static, str>),
    /// The table has no row of this id: `404`.
    #[error("No {resource} has the id {id}.")]
    NotFound {
        /// What a row of the table is called, see [`Model::resource`](crate::Model::resource).
        resource: String,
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

impl StoreError {
    /// The refusal of a business rule, in a sentence for the client.
    #[must_use]
    pub fn refused(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Refused(reason.into())
    }
}

/// Why a [`Table::change`](crate::Table::change) stored nothing: the rule refused with an error of its own, or the
/// table did.
///
/// `?` turns it into the [`StoreError`] of a flat domain, whose rules refuse with it too, and into a [`Problem`] when
/// the error of the rule has one.
#[derive(Debug, thiserror::Error)]
pub enum Changed<E> {
    /// The rule refused, with this error.
    #[error(transparent)]
    Refused(E),
    /// The table has no such row, or cannot store the change.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<Changed<Self>> for StoreError {
    fn from(error: Changed<Self>) -> Self {
        match error {
            Changed::Refused(error) | Changed::Store(error) => error,
        }
    }
}

impl<E: Into<Self>> From<Changed<E>> for Problem {
    fn from(error: Changed<E>) -> Self {
        match error {
            Changed::Refused(error) => error.into(),
            Changed::Store(error) => error.into(),
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        StorageError::from(error).into()
    }
}

impl From<StoreError> for Problem {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::File(error) => error.into(),
            StoreError::Storage(error) => error.into(),
            refusal => refused(&refusal),
        }
    }
}

/// The answer to what the client can correct, in the sentence of the error.
fn refused(refusal: &StoreError) -> Problem {
    let status = match refusal {
        StoreError::Taken(field) => return invalid(field, &refusal.to_string()),
        StoreError::NotFound { .. } => StatusCode::NOT_FOUND,
        StoreError::Outdated(_) => StatusCode::PRECONDITION_FAILED,
        _ => StatusCode::CONFLICT,
    };

    Problem::new(status, refusal.to_string())
}

/// The same answer as a field that breaks a rule of its input.
fn invalid(field: &str, sentence: &str) -> Problem {
    Problem::invalid(json!({ field: [sentence] }))
}

#[cfg(test)]
mod tests {
    use http::StatusCode;

    use super::{Changed, StoreError};
    use crate::problem::Problem;

    #[test]
    fn answers_a_change_as_the_error_that_it_holds() {
        let missing = StoreError::NotFound { resource: String::from("user"), id: String::from("1") };
        let refused = Changed::Refused(StoreError::refused("The user is already deactivated."));

        assert_eq!(Problem::from(refused).status(), StatusCode::CONFLICT);
        assert_eq!(Problem::from(Changed::<StoreError>::Store(missing)).status(), StatusCode::NOT_FOUND);
    }
}
