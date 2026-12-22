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

/// Why a table cannot answer: a missing model is no error, but `None`.
///
/// Its [`Problem`] is a `409` for a conflict, that of the check that refused a change, a `503` when the database
/// is down or too busy, with `Retry-After` when nothing changed, a `507` when a JSON table is
/// full, and a `500` otherwise.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum StorageError {
    /// The change conflicts with other rows, such as an email that another request has just taken.
    #[error(transparent)]
    Conflict(Box<dyn Error + Send + Sync>),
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
    /// The change would make the JSON file of the table larger than 8 MiB.
    #[error("the JSON file of `{table}` is full: move the tables to a database with STORAGE_DRIVER=database")]
    Full {
        /// The name of the table.
        table: &'static str,
    },
    /// The file of the table cannot be read or written, or holds something else than its models.
    #[error(transparent)]
    File(#[from] io::Error),
    /// The database is down, or too busy to answer. Nothing changed: the same request can succeed in a moment.
    #[error(transparent)]
    Unavailable(sqlx::Error),
    /// The connection broke before the answer: the database may have made the change, or not.
    #[error(transparent)]
    Interrupted(sqlx::Error),
    /// The database has no valid address, or refuses the query, such as a value that a `CHECK` refuses.
    #[error(transparent)]
    Database(sqlx::Error),
}

impl StorageError {
    /// Another model has the value of this column, which is one of [`Model::UNIQUE`](super::Model::UNIQUE).
    pub(super) fn taken(table: &str, column: &str) -> Self {
        Self::Conflict(format!("another model of `{table}` has this `{column}`").into())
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
const REFUSALS: [(Applies, Kind); 3] = [
    (is_conflict, |error| StorageError::Conflict(error.into())),
    (is_busy, StorageError::Unavailable),
    (is_ending, StorageError::Interrupted),
];

fn refusal_kind(refusal: &dyn DatabaseError) -> Kind {
    REFUSALS.iter().find(|(applies, _)| applies(refusal)).map_or(StorageError::Database, |(_, kind)| *kind)
}

fn is_conflict(refusal: &dyn DatabaseError) -> bool {
    matches!(
        refusal.kind(),
        ErrorKind::UniqueViolation | ErrorKind::ForeignKeyViolation | ErrorKind::ExclusionViolation
    )
}

fn is_busy(refusal: &dyn DatabaseError) -> bool {
    let mysql = refusal.try_downcast_ref::<MySqlDatabaseError>();

    has_code(refusal, &BUSY) || mysql.is_some_and(|refusal| MYSQL_BUSY.contains(&refusal.number()))
}

fn is_ending(refusal: &dyn DatabaseError) -> bool {
    has_code(refusal, &ENDING)
}

fn has_code(refusal: &dyn DatabaseError, codes: &[&str]) -> bool {
    refusal.code().is_some_and(|code| codes.contains(&&*code))
}

/// The error of a query without an answer: no connection was free, the connection broke, or the code is wrong.
const fn unanswered(error: sqlx::Error) -> StorageError {
    match error {
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => StorageError::Unavailable(error),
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

fn unavailable(error: sqlx::Error) -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The API is busy. Try again in a moment.")
        .with_header(RETRY_AFTER, HeaderValue::from_static("1"))
        .with_cause(error)
}

/// The answer to an error that the same request can meet again. A broken connection has no `Retry-After`: a client that
/// sends its `POST` again could make the change twice.
fn failed(error: StorageError) -> Problem {
    let broken = "The API lost its connection to the data. Read what is stored before you send a change again.";

    match error {
        StorageError::Conflict(_) => {
            Problem::new(StatusCode::CONFLICT, "The data conflicts with what is stored.").with_cause(error)
        }
        StorageError::Interrupted(_) => Problem::new(StatusCode::SERVICE_UNAVAILABLE, broken).with_cause(error),
        _ => stuck(error),
    }
}

/// The answer to an error that lasts until someone repairs it.
fn stuck(error: StorageError) -> Problem {
    if matches!(error, StorageError::Full { .. }) {
        return Problem::new(StatusCode::INSUFFICIENT_STORAGE, "The storage is full.").with_cause(error);
    }

    Problem::internal(error)
}
