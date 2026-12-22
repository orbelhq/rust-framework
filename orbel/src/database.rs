use std::collections::BTreeSet;
use std::str::FromStr;
use std::time::Duration;

use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::mysql::MySqlPool;
use sqlx::pool::PoolOptions;
use sqlx::postgres::PgPool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool};
use sqlx::{Connection, Pool};

use crate::config::Secret;
use crate::problem::Problem;
use crate::storage::StorageError;

/// How long a server that is starting has to answer.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a request waits for a connection: a server that is down must not hold the requests.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);

/// The database of the API: a pool of connections of sqlx, for the tables and for your own queries.
///
/// ```no_run
/// use orbel::{Database, Secret, StorageError};
///
/// # async fn open() -> Result<(), StorageError> {
/// let database = Database::connect(&Secret::new("sqlite:storage/database.sqlite")).await?;
///
/// if let Database::Sqlite(pool) = &database {
///     sqlx::query("VACUUM").execute(pool).await?;
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub enum Database {
    /// A file on this computer. It compares the texts of the dates: to compare a date with a column of a
    /// [`Table`](crate::Table) in your own query, bind it in UTC as `2026-12-22T10:00:00.000000000Z`.
    Sqlite(SqlitePool),
    /// A server of `PostgreSQL`.
    Postgres(PgPool),
    /// A server of `MySQL` or `MariaDB`.
    MySql(MySqlPool),
}

impl Database {
    /// Connects to the database of an address that starts with `sqlite:`, `postgres:` or `mysql:`.
    ///
    /// The file of `SQLite` is created when it is missing. Its writes go through a log beside it, so that the reads do
    /// not wait for them: keep both on a disk of this computer, and make a copy with `VACUUM INTO`. A server that is
    /// starting has 30 seconds to answer. Once the database is connected, a request waits 3 seconds for a connection,
    /// then answers `503`. For other settings, such as a file that is read only, build the pool with sqlx.
    ///
    /// # Errors
    ///
    /// When the address is of no known database, or this one does not answer.
    pub async fn connect(address: &Secret) -> Result<Self, StorageError> {
        let url = address.expose();

        if url.starts_with("sqlite:") { Ok(Self::Sqlite(sqlite(url).await?)) } else { Self::server(url).await }
    }

    async fn server(url: &str) -> Result<Self, StorageError> {
        match url.split(':').next() {
            Some("postgres" | "postgresql") => Ok(Self::Postgres(connect(url).await?)),
            Some("mysql" | "mariadb") => Ok(Self::MySql(connect(url).await?)),
            _ => Err(unknown_address()),
        }
    }

    /// Tells whether the database answers now.
    ///
    /// # Errors
    ///
    /// When it does not.
    pub async fn ping(&self) -> Result<(), StorageError> {
        let answered = match self {
            Self::Sqlite(pool) => ping(pool).await,
            Self::Postgres(pool) => ping(pool).await,
            Self::MySql(pool) => ping(pool).await,
        };

        Ok(answered?)
    }

    /// Applies the migrations that are not applied yet, such as those of `sqlx::migrate!("database/migrations")`.
    ///
    /// # Errors
    ///
    /// When a migration fails, or one that was applied has changed since.
    pub async fn migrate(&self, migrations: &Migrator) -> Result<(), StorageError> {
        let migrated = match self {
            Self::Sqlite(pool) => migrations.run(pool).await,
            Self::Postgres(pool) => migrations.run(pool).await,
            Self::MySql(pool) => migrations.run(pool).await,
        };

        Ok(migrated.map_err(sqlx::Error::from)?)
    }

    /// The versions of the migrations that the database has applied.
    ///
    /// # Errors
    ///
    /// When the database cannot be read.
    pub async fn applied(&self, migrations: &Migrator) -> Result<BTreeSet<i64>, StorageError> {
        let table = &migrations.table_name;
        let applied = match self {
            Self::Sqlite(pool) => versions(&mut *pool.acquire().await?, table).await,
            Self::Postgres(pool) => versions(&mut *pool.acquire().await?, table).await,
            Self::MySql(pool) => versions(&mut *pool.acquire().await?, table).await,
        };

        Ok(applied.map_err(sqlx::Error::from)?)
    }
}

/// The versions in the table where sqlx keeps them, created when it is missing.
async fn versions<C: Migrate + Send>(connection: &mut C, table: &str) -> Result<BTreeSet<i64>, MigrateError> {
    connection.ensure_migrations_table(table).await?;
    let applied = connection.list_applied_migrations(table).await?;

    Ok(applied.into_iter().map(|migration| migration.version).collect())
}

async fn sqlite(url: &str) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(url)?.create_if_missing(true).journal_mode(SqliteJournalMode::Wal);

    pool_options().connect_with(options).await
}

/// The settings of the pool that serves the requests.
fn pool_options<D: sqlx::Database>() -> PoolOptions<D> {
    PoolOptions::new().acquire_timeout(ACQUIRE_TIMEOUT)
}

/// The pool of a server, once this one answers. A pool keeps the wait that it starts with: the first connection has its
/// own, which waits longer.
async fn connect<D: sqlx::Database>(url: &str) -> sqlx::Result<Pool<D>> {
    let starting = PoolOptions::<D>::new().max_connections(1).acquire_timeout(START_TIMEOUT);
    starting.connect(url).await?.close().await;

    pool_options().connect(url).await
}

async fn ping<D: sqlx::Database>(pool: &Pool<D>) -> sqlx::Result<()> {
    pool.acquire().await?.ping().await
}

/// The setting `DATABASE_URL` is missing, or names no database that this crate knows.
pub(crate) fn unknown_address() -> StorageError {
    let reason = "DATABASE_URL must start with `sqlite:`, `postgres:` or `mysql:`";

    sqlx::Error::Configuration(reason.into()).into()
}

/// The error of a query of the application, answered as that of a table: see [`StorageError`].
impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        StorageError::from(error).into()
    }
}
