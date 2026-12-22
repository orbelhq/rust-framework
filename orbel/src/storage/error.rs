use std::error::Error;
use std::io;

use http::StatusCode;
use http::header::{HeaderValue, RETRY_AFTER};
use sqlx::error::{DatabaseError, ErrorKind};
use sqlx::mysql::MySqlDatabaseError;
use thiserror::Error as ThisError;

use crate::problem::Problem;

/// The codes of a refusal that changed nothing and that passes: `SQLite` waited too long for another writer (`5`,
/// `261`, `517`), and a server ended a transaction because of another one (`40001`, `40P01`) or of a lock (`55P03`).
const BUSY: [&str; 6] = ["5", "261", "517", "40001", "40P01", "55P03"];
/// The refusals of `MySQL` that pass too, and that only their number tells: it has no connection left, or waited too
/// long for a lock.
const MYSQL_BUSY: [u16; 2] = [1040, 1205];
/// The codes of a server that ends the connection, `PostgreSQL` then `MySQL`.
const ENDING: [&str; 2] = ["57P01", "08S01"];
/// The code of a row that `ON DELETE RESTRICT` keeps, in `PostgreSQL` since its version 18.
const RESTRICTED: [&str; 1] = ["23001"];
/// The code and the message of `SQLite` for the same: the code alone is that of any trigger.
const SQLITE_RESTRICTED: (&str, &str) = ("1811", "FOREIGN KEY constraint failed");
/// The codes of a disk without room, `SQLite` then `PostgreSQL`.
const FULL: [&str; 2] = ["13", "53100"];
/// The refusals of `MySQL` for the same, which only their number tells: the disk or the table is full.
const MYSQL_FULL: [u16; 2] = [1021, 1114];

/// Why a table cannot answer: a missing model is no error, but `None`.
///
/// Its [`Problem`] is a `409` for a duplicate or a broken reference, that of the check that refused a change, a `503`
/// when the database is down or too busy, with `Retry-After` when nothing changed, a `507` when a JSON table or the
/// disk is full, and a `500` otherwise.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum StorageError {
    /// Another row has a value that no two share, such as an email that another request has just taken: a `UNIQUE` or
    /// an `EXCLUDE` constraint of the database, or [`Model::UNIQUE`](super::Model::UNIQUE) in a JSON file.
    #[error(transparent)]
    Duplicate(Box<dyn Error + Send + Sync>),
    /// The change breaks a `FOREIGN KEY`: it deletes a row that another one names, or names a row that does not exist.
    /// A JSON file has no such constraint.
    #[error(transparent)]
    Reference(Box<dyn Error + Send + Sync>),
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
    /// [`Model::values`](super::Model::values) forgets a field of the model, which a database would lose.
    #[error("the `values` of the model of `{table}` have no column `{column}` for its field")]
    MissingColumn {
        /// The name of the table.
        table: &'static str,
        /// The name of the field.
        column: String,
    },
    /// There is no room for the change: the JSON file of the table would be larger than 8 MiB, or the disk of the
    /// database is full.
    #[error(transparent)]
    Full(Box<dyn Error + Send + Sync>),
    /// The file of the table cannot be read or written, or holds something else than its models.
    #[error(transparent)]
    File(#[from] io::Error),
    /// The database is down or too busy to answer, or the transactions keep the JSON files too long. Nothing changed:
    /// the same request can succeed in a moment.
    #[error(transparent)]
    Unavailable(Box<dyn Error + Send + Sync>),
    /// The connection broke before the answer: the database may have made the change, or not.
    #[error(transparent)]
    Interrupted(sqlx::Error),
    /// The transaction has ended: with its commit, with an error of one of its changes, or because it was dropped.
    #[error("the transaction has ended: nothing more can be read or changed in it")]
    Finished,
    /// The database has no valid address, or refuses the query, such as a value that a `CHECK` refuses.
    #[error(transparent)]
    Database(sqlx::Error),
}

impl StorageError {
    /// The JSON file of the table has no room for the change.
    pub(super) fn full(table: &str) -> Self {
        let reason = "is full: move the tables to a database with STORAGE_DRIVER=database";

        Self::Full(format!("the JSON file of `{table}` {reason}").into())
    }

    /// Another model has the value of this column, which is one of [`Model::UNIQUE`](super::Model::UNIQUE).
    pub(super) fn taken(table: &str, column: &str) -> Self {
        Self::Duplicate(format!("another model of `{table}` has this `{column}`").into())
    }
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
const REFUSALS: [(Applies, Kind); 5] = [
    (is_duplicate, |error| StorageError::Duplicate(error.into())),
    (is_reference, |error| StorageError::Reference(error.into())),
    (is_full, |error| StorageError::Full(error.into())),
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

fn is_full(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &FULL) || has_number(refusal, &MYSQL_FULL)
}

fn is_busy(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &BUSY) || has_number(refusal, &MYSQL_BUSY)
}

fn is_ending(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &ENDING)
}

fn has_code(refusal: &dyn DatabaseError, codes: &[&str]) -> bool {
    refusal.code().is_some_and(|code| codes.contains(&&*code))
}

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
            StorageError::Refused(problem) => problem,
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
        _ => stuck(error),
    }
}

fn conflicting(error: StorageError) -> Problem {
    let detail = match error {
        StorageError::Reference(_) => "The resource is used by another one, or names one that does not exist.",
        _ => "The data conflicts with what is stored.",
    };

    Problem::new(StatusCode::CONFLICT, detail).with_cause(error)
}

/// The answer to an error that lasts until someone repairs it.
fn stuck(error: StorageError) -> Problem {
    match error {
        StorageError::Full(_) => Problem::full(error),
        StorageError::File(error) => error.into(),
        _ => Problem::internal(error),
    }
}
