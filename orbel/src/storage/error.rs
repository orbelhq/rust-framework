use std::error::Error;

use http::StatusCode;
use http::header::{HeaderValue, RETRY_AFTER};
use sqlx::error::{DatabaseError, ErrorKind};
#[cfg(feature = "mysql")]
use sqlx::mysql::MySqlDatabaseError;
use thiserror::Error as ThisError;

use super::Model;
use crate::domain::StoreError;
use crate::problem::Problem;

/// The codes of a refusal that changed nothing and that passes: `SQLite` waited too long for another writer (`5`,
/// `261`, `517`), and a server ended a transaction because of another one (`40001`, `40P01`) or of a lock (`55P03`).
const BUSY: [&str; 6] = ["5", "261", "517", "40001", "40P01", "55P03"];
/// The refusals of `MySQL` that pass too, and that only their number tells: it has no connection left, or waited too
/// long for a lock.
#[cfg(feature = "mysql")]
const MYSQL_BUSY: [u16; 2] = [1040, 1205];
/// The codes of a server that ends the connection, `PostgreSQL` then `MySQL`.
const ENDING: [&str; 2] = ["57P01", "08S01"];
/// The code of a row that `ON DELETE RESTRICT` keeps, in `PostgreSQL` since its version 18.
const RESTRICTED: [&str; 1] = ["23001"];
/// The code and the message of `SQLite` for the same: the code alone is that of any trigger.
const SQLITE_RESTRICTED: (&str, &str) = ("1811", "FOREIGN KEY constraint failed");

/// Why the database cannot answer, or refuses a change.
///
/// Its [`Problem`] is a `409` for a duplicate or a broken reference, a `503` when the database is down or too busy,
/// with `Retry-After` when nothing changed, and a `500` otherwise.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum StorageError {
    /// Another row has values that no two share: a `UNIQUE` constraint on several columns, or an `EXCLUDE` one. A table
    /// answers [`StoreError::Taken`] when the constraint is that of one column of the model. `MySQL` calls a
    /// constraint without a name after its first column: name those of several columns.
    #[error(transparent)]
    Duplicate(Box<dyn Error + Send + Sync>),
    /// The change breaks a `FOREIGN KEY`: it deletes a row that another one names, or names a row that does not exist.
    #[error(transparent)]
    Reference(Box<dyn Error + Send + Sync>),
    /// The database is down or too busy to answer. Nothing changed: the same request can succeed in a moment.
    #[error(transparent)]
    Unavailable(Box<dyn Error + Send + Sync>),
    /// The connection broke before the answer: the database may have made the change, or not.
    #[error(transparent)]
    Interrupted(sqlx::Error),
    /// The transaction has ended: with its commit, with an error of one of its changes, or because it was dropped.
    #[error("the transaction has ended: nothing more can be read or changed in it")]
    Finished,
    /// The tables of a transaction cannot start another one, nor give the connections of the database: a query of its
    /// own takes that of [`Transaction::connection`](crate::Transaction::connection).
    #[error("the storage is already in a transaction")]
    InTransaction,
    /// The database refuses the query, such as an unknown column or a value that a `CHECK` refuses.
    #[error(transparent)]
    Database(sqlx::Error),
}

/// How the database ends the name that it gives to the constraint of a column, or a migration that writes it.
const ENDINGS: [&str; 5] = ["", "_key", "_unique", "_index", "_idx"];

/// The error of a write of the model: [`StoreError::Taken`] when another row has the value of one of its columns.
pub(super) fn refused<T: Model>(model: &T, error: sqlx::Error) -> StoreError {
    let refusal = error.as_database_error().filter(|refusal| refusal.is_unique_violation());
    let name = refusal.and_then(|refusal| constraint(refusal, T::TABLE));
    let taken =
        name.and_then(|name| model.values().into_iter().map(|(column, _)| column).find(|column| is_of(name, column)));

    taken.map_or_else(|| error.into(), StoreError::Taken)
}

/// The name of the constraint, without the table that it starts with. `PostgreSQL` gives it apart, the others at the
/// end of their message, `SQLite` as the columns: `UNIQUE constraint failed: users.email`, `Duplicate entry 'ada' for
/// key 'users.email'`.
fn constraint<'refusal>(refusal: &'refusal dyn DatabaseError, table: &str) -> Option<&'refusal str> {
    let message = refusal.message();
    let at_the_end = || message.rsplit_once("for key ").or_else(|| message.split_once("failed: "));
    let name = refusal.constraint().or_else(|| Some(at_the_end()?.1))?.trim_matches('\'');

    // A migration for MySQL can name its constraint `users_email_unique`, which the server writes after `users.`.
    let name = name.strip_prefix(table).map_or(name, |rest| rest.trim_start_matches('.'));
    Some(name.strip_prefix(table).unwrap_or(name).trim_start_matches('_'))
}

/// Tells whether the constraint is that of this column alone.
fn is_of(constraint: &str, column: &str) -> bool {
    constraint.strip_prefix(column).is_some_and(|ending| ENDINGS.contains(&ending))
}

impl From<sqlx::Error> for StorageError {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::Database(refusal) => refusal_kind(&**refusal)(error),
            _ => unanswered(error),
        }
    }
}

/// Tells whether a refusal is of a kind.
type Applies = fn(&dyn DatabaseError) -> bool;
/// The kind of error that a refusal becomes.
type Kind = fn(sqlx::Error) -> StorageError;

/// What a refusal of the database is, the first that applies: a mistake of the API when none does.
const REFUSALS: [(Applies, Kind); 4] = [
    (is_duplicate, |error| StorageError::Duplicate(error.into())),
    (is_reference, |error| StorageError::Reference(error.into())),
    (is_busy, |error| StorageError::Unavailable(error.into())),
    (is_ending, StorageError::Interrupted),
];

fn refusal_kind(refusal: &dyn DatabaseError) -> Kind {
    REFUSALS.iter().find(|(applies, _)| applies(refusal)).map_or(StorageError::Database, |(_, kind)| *kind)
}

fn is_duplicate(refusal: &dyn DatabaseError) -> bool {
    matches!(refusal.kind(), ErrorKind::UniqueViolation | ErrorKind::ExclusionViolation)
}

fn is_reference(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &RESTRICTED) || is_restricted(refusal) || refusal.kind() == ErrorKind::ForeignKeyViolation
}

fn is_restricted(refusal: &dyn DatabaseError) -> bool {
    let (code, message) = SQLITE_RESTRICTED;

    has_code(refusal, &[code]) && refusal.message() == message
}

/// Tells whether the refusal changed nothing and passes: the same statement can succeed in a moment.
pub(crate) fn is_busy(refusal: &dyn DatabaseError) -> bool {
    #[cfg(feature = "mysql")]
    if has_number(refusal, &MYSQL_BUSY) {
        return true;
    }

    has_code(refusal, &BUSY)
}

fn is_ending(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &ENDING)
}

fn has_code(refusal: &dyn DatabaseError, codes: &[&str]) -> bool {
    refusal.code().is_some_and(|code| codes.contains(&&*code))
}

#[cfg(feature = "mysql")]
fn has_number(refusal: &dyn DatabaseError, numbers: &[u16]) -> bool {
    refusal.try_downcast_ref::<MySqlDatabaseError>().is_some_and(|refusal| numbers.contains(&refusal.number()))
}

/// The error of a query without an answer: no connection was free, the connection broke, or the code is wrong.
fn unanswered(error: sqlx::Error) -> StorageError {
    match error {
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => StorageError::Unavailable(error.into()),
        sqlx::Error::Io(_) => StorageError::Interrupted(error),
        _ => StorageError::Database(error),
    }
}

impl From<StorageError> for Problem {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Unavailable(error) => unavailable(error),
            other => failed(other),
        }
    }
}

fn unavailable(error: Box<dyn Error + Send + Sync>) -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The API is busy. Try again in a moment.")
        .with_header(RETRY_AFTER, HeaderValue::from_static("1"))
        .with_cause(error)
}

/// The answer to an error that the same request can meet again. A broken connection has no `Retry-After`: a client that
/// sends its `POST` again could make the change twice.
fn failed(error: StorageError) -> Problem {
    let broken = "The API lost its connection to the data. Read what is stored before you send a change again.";

    match error {
        StorageError::Interrupted(_) => Problem::new(StatusCode::SERVICE_UNAVAILABLE, broken).with_cause(error),
        StorageError::Duplicate(_) | StorageError::Reference(_) => conflicting(error),
        _ => Problem::internal(error),
    }
}

fn conflicting(error: StorageError) -> Problem {
    let detail = match error {
        StorageError::Reference(_) => "The resource is used by another one, or names one that does not exist.",
        _ => "The data conflicts with what is stored.",
    };

    Problem::new(StatusCode::CONFLICT, detail).with_cause(error)
}
