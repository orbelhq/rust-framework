use std::collections::BTreeSet;
use std::str::FromStr;

use http::StatusCode;
use http::header::{HeaderValue, RETRY_AFTER};
use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::mysql::MySqlPool;
use sqlx::postgres::PgPool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

use crate::config::Secret;
use crate::problem::Problem;
use crate::storage::StorageError;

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
    /// A file on this computer.
    Sqlite(SqlitePool),
    /// A server of `PostgreSQL`.
    Postgres(PgPool),
    /// A server of `MySQL` or `MariaDB`.
    MySql(MySqlPool),
}

impl Database {
    /// Connects to the database of an address that starts with `sqlite:`, `postgres:` or `mysql:`. The file of
    /// `SQLite` is created when it is missing. A server that is starting has 30 seconds to answer.
    /// For other settings of the pool, build it with sqlx.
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
            Some("postgres" | "postgresql") => Ok(Self::Postgres(PgPool::connect(url).await?)),
            Some("mysql" | "mariadb") => Ok(Self::MySql(MySqlPool::connect(url).await?)),
            _ => Err(unknown_address()),
        }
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
    SqlitePool::connect_with(SqliteConnectOptions::from_str(url)?.create_if_missing(true)).await
}

/// The setting `DATABASE_URL` is missing, or names no database that this crate knows.
pub(crate) fn unknown_address() -> StorageError {
    let reason = "DATABASE_URL must start with `sqlite:`, `postgres:` or `mysql:`";

    sqlx::Error::Configuration(reason.into()).into()
}

/// An unexpected error of the database: a `500`, or a `503` with `Retry-After` when no connection was free in time.
impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::PoolTimedOut) {
            let busy = Self::new(StatusCode::SERVICE_UNAVAILABLE, "The API is busy. Try again in a moment.");

            return busy.with_header(RETRY_AFTER, HeaderValue::from_static("1")).with_cause(error);
        }

        Self::internal(error)
    }
}
