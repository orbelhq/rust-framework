//! The tables of the application, in the database that `DATABASE_URL` names.

mod check;
mod connection;
mod dates;
mod engine;
mod error;
mod fake;
mod records;
mod seeder;
mod selection;
mod sql;
mod statements;
mod table;
mod transaction;

use std::fmt;
use std::sync::{Arc, OnceLock};

use sea_query::Value;
use sqlx::FromRow;
use sqlx::mysql::MySqlRow;
use sqlx::postgres::PgRow;
use sqlx::sqlite::SqliteRow;

use crate::config::Config;
use crate::database::{DatabaseUrl, Pool};
use connection::{Link, Place};

pub use check::Check;
pub use error::StorageError;
pub(crate) use error::is_busy;
pub use fake::Fake;
pub use seeder::Seed;
pub use seeder::Seeder;
pub(crate) use seeder::{Seeds, seed};
pub use selection::Selection;
pub use table::Table;
pub use transaction::{Connection, Transaction};

/// The values of the columns of a model, by name.
pub type Values = Vec<(&'static str, Value)>;

/// A type that a [`Table`] keeps, a row for each value.
///
/// ```
/// use orbel::{Model, Values};
///
/// #[derive(Debug, Clone, sqlx::FromRow)]
/// struct User {
///     id: i64,
///     email: String,
///     active: bool,
/// }
///
/// impl Model for User {
///     const TABLE: &'static str = "users";
///
///     fn values(&self) -> Values {
///         // A new field is an error here until its column is written.
///         let Self { id: _, email, active } = self;
///
///         vec![("email", email.into()), ("active", (*active).into())]
///     }
/// }
/// ```
pub trait Model:
    Clone
    + for<'row> FromRow<'row, SqliteRow>
    + for<'row> FromRow<'row, PgRow>
    + for<'row> FromRow<'row, MySqlRow>
    + Send
    + Sync
    + Unpin
    + 'static
{
    /// The name of its table, such as `users`, that a migration creates with a key `id` that the database increments.
    const TABLE: &'static str;

    /// The value of each column, but the id, which the table alone gives.
    fn values(&self) -> Values;
}

/// The tables of the API. Its clones share the same connections, which the first query opens.
#[derive(Clone)]
pub struct Storage(Source);

/// Where the tables find their connection.
#[derive(Clone)]
enum Source {
    Database(Arc<Lazy>),
    Transaction(Place),
}

/// The pool of a database, made with the first query: an application is declared without the runtime that a pool needs.
struct Lazy {
    url: DatabaseUrl,
    most: u32,
    pool: OnceLock<Pool>,
}

impl Lazy {
    fn pool(&self) -> &Pool {
        self.pool.get_or_init(|| Pool::new(&self.url, self.most))
    }
}

impl Storage {
    /// The tables of the database of `DATABASE_URL`.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        let (url, most) = (config.database_url.clone(), config.database_max_connections.get());

        Self(Source::Database(Arc::new(Lazy { url, most, pool: OnceLock::new() })))
    }

    /// The connections to the database, for a query that a [`Table`] cannot write.
    ///
    /// # Errors
    ///
    /// [`StorageError::InTransaction`] in the tables of a [`Transaction`], which has one connection of its own: a query
    /// of the pool would not be part of it.
    pub fn pool(&self) -> Result<&Pool, StorageError> {
        match &self.0 {
            Source::Database(database) => Ok(database.pool()),
            Source::Transaction(_) => Err(StorageError::InTransaction),
        }
    }

    /// Starts several changes that are all stored, or none of them.
    ///
    /// # Errors
    ///
    /// When the database does not answer, or [`StorageError::InTransaction`] in the tables of a [`Transaction`].
    pub async fn begin(&self) -> Result<Transaction, StorageError> {
        Transaction::begin(self.pool()?).await
    }

    fn link(&self) -> Link {
        match &self.0 {
            Source::Database(database) => Link::to(database.pool()),
            Source::Transaction(place) => place.clone().into(),
        }
    }

    const fn within(place: Place) -> Self {
        Self(Source::Transaction(place))
    }
}

impl fmt::Debug for Storage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Storage").finish_non_exhaustive()
    }
}
