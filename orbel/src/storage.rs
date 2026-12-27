//! The tables of the application, in the database that `DATABASE_URL` names.

mod check;
mod connection;
mod current;
#[cfg(feature = "sqlite")]
mod dates;
mod engine;
mod error;
mod fake;
mod id;
mod records;
mod row;
mod seeder;
mod selection;
mod sql;
mod statement;
mod statements;
mod table;
mod transaction;
mod turns;

use std::any::type_name;
use std::fmt;
use std::sync::{Arc, OnceLock};

use sea_query::Value;

use crate::config::Config;
use crate::database::{DatabaseUrl, Limits, Patience, Pool};
use connection::{Link, Place};
use current::Current;
use row::FromAnyRow;
use turns::Turns;

pub use check::Check;
#[cfg(feature = "sqlite")]
pub(crate) use engine::Engine;
pub(crate) use engine::on_engine;
pub use error::StorageError;
pub use fake::Fake;
pub use id::Id;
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
///     type Id = i64;
///
///     const TABLE: &'static str = "users";
///     const COLUMNS: &'static [&'static str] = &["email", "active"];
///
///     fn id(&self) -> &i64 {
///         &self.id
///     }
///
///     fn values(&self) -> Values {
///         // A new field is an error here until its column is written.
///         let Self { id: _, email, active } = self;
///
///         vec![("email", email.into()), ("active", (*active).into())]
///     }
/// }
/// ```
pub trait Model: Clone + Send + Sync + FromAnyRow + 'static {
    /// The type of its id: `i64` when the database increments it, or `String` when the model gives it, such as a UUID.
    type Id: Id;

    /// The name of its table, such as `users`, that a migration creates with a key `id`.
    const TABLE: &'static str;

    /// The columns that it reads, but the id. Name them: without them it reads every column, and a migration that adds
    /// one while the API runs makes the queries that are ready in the open connections fail once each.
    const COLUMNS: &'static [&'static str] = &[];

    /// Its id. The one that the database increments is only known once the row is stored: give 0 before.
    fn id(&self) -> &Self::Id;

    /// The value of each column, but the id.
    fn values(&self) -> Values;

    /// What a row is called in the `404` that a client reads: the name of the type in words, `order line` for an
    /// `OrderLine`. Give another one to a type whose name says how it is stored, such as `OrderRow`.
    #[must_use]
    fn resource() -> String {
        words(type_name::<Self>())
    }
}

/// The name of a type, without its module, in lower case words: `order line` for `shop::OrderLine`.
fn words(name: &str) -> String {
    let own = name.split('<').next().and_then(|path| path.rsplit("::").next()).unwrap_or(name);
    let spelled = own.chars().flat_map(|letter| letter.is_uppercase().then_some(' ').into_iter().chain([letter]));

    spelled.collect::<String>().trim_start().to_lowercase()
}

/// The tables of the API. Its clones share the same connections, which the first query opens.
#[derive(Clone)]
pub struct Storage {
    source: Source,
    /// The connections to the replica of `DATABASE_READ_URL`, without which the database itself is read.
    replica: Option<Arc<Lazy>>,
    /// Whether these are the tables of [`Storage::replica`].
    is_replica: bool,
}

/// Where the tables find their connection.
#[derive(Clone)]
enum Source {
    Database(Arc<Lazy>),
    Transaction(Place),
}

/// The pool of a database, made with the first query: an application is declared without the runtime that a pool needs.
pub(crate) struct Lazy {
    url: DatabaseUrl,
    limits: Limits,
    pool: OnceLock<Pool>,
    turns: Turns,
}

impl Lazy {
    fn new(url: DatabaseUrl, limits: Limits) -> Arc<Self> {
        Arc::new(Self { url, limits, pool: OnceLock::new(), turns: Turns::new() })
    }

    /// How long to wait for the answers of the database.
    fn patience(&self) -> Patience {
        self.url.patience(self.limits)
    }

    fn pool(&self) -> &Pool {
        self.pool.get_or_init(|| Pool::new(&self.url, self.limits))
    }
}

impl Storage {
    /// The tables of the database of `DATABASE_URL`.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        let (main, limits) = (&config.database_url, Limits::from(config));
        let replica = config.variables.database_read_url(main).ok().flatten();

        Self {
            source: Source::Database(Lazy::new(main.clone(), limits)),
            replica: replica.map(|url| Lazy::new(url, limits.read_only())),
            is_replica: false,
        }
    }

    /// The same tables, read in the replica that `DATABASE_READ_URL` names, or in the same database without it: for the
    /// reads that may miss the last changes, such as a list or a report.
    ///
    /// ```
    /// use orbel::{Model, Storage, Table};
    ///
    /// fn reports<Report: Model>(storage: &Storage) -> Table<Report> {
    ///     Table::new(&storage.replica())
    /// }
    /// ```
    ///
    /// In the tables of a [`Transaction`], and in the handler of an [`idempotent`](crate::Route::idempotent) route, it
    /// reads in the transaction. A write is [`StorageError::Replica`]. Only the server of a real replica refuses one
    /// that a query of [`pool`](Self::pool) makes.
    ///
    /// The replica is that of the `variables` of the configuration, a server of the same kind as its `database_url`. A
    /// `PgBouncer` in front of it needs `ignore_startup_parameters = options`: `PostgreSQL` learns there that the
    /// connection only reads.
    #[must_use]
    pub fn replica(&self) -> Self {
        Self { is_replica: true, ..self.clone() }
    }

    /// The connections to the database, for a query that a [`Table`] cannot write.
    ///
    /// The server stops it at `DATABASE_TIMEOUT`. One that froze stops nothing: the query then waits until the
    /// `WRITE_TIMEOUT` of the request, or less with a `tokio::time::timeout` around it.
    ///
    /// In `SQLite`, a change made here does not wait in the order of those of the tables, and others can go before it:
    /// make it with [`Transaction::connection`].
    ///
    /// # Errors
    ///
    /// [`StorageError::InTransaction`] in the tables of a [`Transaction`], which has one connection of its own: a query
    /// of the pool would not be part of it. So it is in the handler of an [`idempotent`](crate::Route::idempotent)
    /// route.
    pub fn pool(&self) -> Result<&Pool, StorageError> {
        match &self.source {
            Source::Database(database) if Current::of(database).is_none() => Ok(self.reached(database).pool()),
            _ => Err(StorageError::InTransaction),
        }
    }

    /// Starts several changes that are all stored, or none of them.
    ///
    /// In the handler of an [`idempotent`](crate::Route::idempotent) route, they join the transaction of the request:
    /// its end stores them. Dropped there without a commit, they make the request answer `500`, unless it answers an
    /// error, and nothing of it is stored.
    ///
    /// # Errors
    ///
    /// When the database does not answer, [`StorageError::InTransaction`] in the tables of a [`Transaction`], or
    /// [`StorageError::Replica`] in those of a [`replica`](Self::replica).
    pub async fn begin(&self) -> Result<Transaction, StorageError> {
        self.to_write()?;

        match &self.source {
            Source::Database(database) => match Current::of(database) {
                Some(current) => Transaction::join(current),
                None => Transaction::begin(database).await,
            },
            Source::Transaction(_) => Err(StorageError::InTransaction),
        }
    }

    /// Refuses the writes to a replica.
    const fn to_write(&self) -> Result<&Self, StorageError> {
        if self.is_replica { Err(StorageError::Replica) } else { Ok(self) }
    }

    fn link(&self) -> Link {
        match &self.source {
            Source::Database(database) => {
                Current::of(database).map_or_else(|| Link::to(self.reached(database)), |current| current.place.into())
            }
            Source::Transaction(place) => place.clone().into(),
        }
    }

    /// The database that a query out of a transaction reaches: this one, or its replica.
    fn reached<'own>(&'own self, main: &'own Lazy) -> &'own Lazy {
        self.replica.as_deref().filter(|_| self.is_replica).unwrap_or(main)
    }

    const fn within(place: Place) -> Self {
        Self { source: Source::Transaction(place), replica: None, is_replica: false }
    }
}

impl fmt::Debug for Storage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Storage").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn names_a_type_in_words() {
        let names = [("shop::orders::OrderLine", "order line"), ("Member", "member"), ("a::Kept<b::Row>", "kept")];

        for (name, expected) in names {
            assert_eq!(words(name), expected);
        }
    }
}
