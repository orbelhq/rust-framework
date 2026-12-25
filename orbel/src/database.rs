#[cfg(feature = "postgres")]
mod concurrent;
mod erase;
mod limits;
#[cfg(any(feature = "postgres", feature = "mysql"))]
mod migrations;
mod patience;
mod replica;
#[cfg(any(feature = "postgres", feature = "mysql"))]
mod server;
#[cfg(feature = "sqlite")]
mod sqlite;

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::pool::PoolOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, FromRow, IntoArguments, query_as};

use crate::date_time::DateTime;
use crate::problem::Problem;
use crate::storage::{StorageError, on_engine};
#[cfg(feature = "mysql")]
pub(crate) use erase::new_database;
#[cfg(feature = "postgres")]
pub(crate) use erase::new_schema;
pub(crate) use limits::{DATABASE_TIMEOUT, Limits};
pub(crate) use patience::Patience;
#[cfg(any(feature = "postgres", feature = "mysql"))]
use server::{beside, ping};
#[cfg(feature = "sqlite")]
use sqlite::{lasting, logged};

/// How long a request waits for a connection of the pool.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);

/// The address of a database: `sqlite:storage/database.sqlite`, `postgres://...` or `mysql://...`, each with the
/// feature of its name.
///
/// Its password never reaches a log.
///
/// ```
/// use orbel::DatabaseUrl;
///
/// assert!("sqlite:storage/database.sqlite".parse::<DatabaseUrl>().is_ok());
/// assert!("redis://localhost".parse::<DatabaseUrl>().is_err());
/// ```
#[derive(Clone)]
pub struct DatabaseUrl(Address);

#[derive(Clone)]
enum Address {
    #[cfg(feature = "sqlite")]
    Sqlite(sqlx::sqlite::SqliteConnectOptions),
    /// An `SQLite` database without a file, which lasts as long as its connection.
    #[cfg(feature = "sqlite")]
    Memory(sqlx::sqlite::SqliteConnectOptions),
    #[cfg(feature = "postgres")]
    Postgres(sqlx::postgres::PgConnectOptions),
    #[cfg(feature = "mysql")]
    MySql(sqlx::mysql::MySqlConnectOptions),
}

/// The databases by the name that their address starts with, and the feature of each.
const ENGINES: [(&str, &str); 5] = [
    ("sqlite", "sqlite"),
    ("postgres", "postgres"),
    ("postgresql", "postgres"),
    ("mysql", "mysql"),
    ("mariadb", "mysql"),
];

/// Why a text is the address of no database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DatabaseUrlError {
    /// It is not of the form that one of the databases reads.
    #[error("the address of a database starts with `sqlite:`, `postgres:` or `mysql:`")]
    Malformed,
    /// It names a database that the project was built without: the feature that it needs.
    #[error("the project was built without the feature `{0}` of `orbel`")]
    Disabled(&'static str),
}

/// Why no enabled database reads an address that starts with this name.
fn refused(name: &str) -> DatabaseUrlError {
    let known = ENGINES.iter().find(|(engine, _)| *engine == name);

    known.map_or(DatabaseUrlError::Malformed, |(_, feature)| DatabaseUrlError::Disabled(feature))
}

impl FromStr for DatabaseUrl {
    type Err = DatabaseUrlError;

    fn from_str(text: &str) -> Result<Self, DatabaseUrlError> {
        let name = text.split(':').next().unwrap_or_default();
        let address = match name {
            #[cfg(feature = "sqlite")]
            "sqlite" => text.parse().map(|options| sqlite::address(text, options)),
            #[cfg(feature = "postgres")]
            "postgres" | "postgresql" => text.parse().map(Address::Postgres),
            #[cfg(feature = "mysql")]
            "mysql" | "mariadb" => text.parse().map(Address::MySql),
            _ => return Err(refused(name)),
        };

        address.map(Self).map_err(|_| DatabaseUrlError::Malformed)
    }
}

impl DatabaseUrl {
    /// The database of the tests: in memory for `SQLite`, and `shop_test` beside `shop` on a server, with the same user
    /// and the same options.
    pub(crate) fn of_tests(&self) -> Self {
        Self(match &self.0 {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(_) | Address::Memory(_) => Address::Memory(sqlite::in_memory()),
            #[cfg(feature = "postgres")]
            Address::Postgres(options) => Address::Postgres(options.clone().database(&beside(options.get_database()))),
            #[cfg(feature = "mysql")]
            Address::MySql(options) => Address::MySql(options.clone().database(&beside(options.get_database()))),
        })
    }

    /// From where the tables can be erased. `MySQL` erases the whole database: whoever connects to it meanwhile is
    /// refused, so this is another one, that every user can open.
    pub(crate) fn outside(&self) -> Self {
        Self(match &self.0 {
            #[cfg(feature = "mysql")]
            Address::MySql(options) => Address::MySql(options.clone().database("information_schema")),
            #[cfg(feature = "sqlite")]
            address @ (Address::Sqlite(_) | Address::Memory(_)) => address.clone(),
            #[cfg(feature = "postgres")]
            address @ Address::Postgres(_) => address.clone(),
        })
    }
}

impl Default for DatabaseUrl {
    /// `sqlite:storage/database.sqlite`. Without the feature `sqlite`, the server that the variables of its own client
    /// name, such as `PGHOST`, or else that of this computer.
    fn default() -> Self {
        let [first, ..] = [
            #[cfg(feature = "sqlite")]
            Address::Sqlite(sqlite::options("storage/database.sqlite")),
            #[cfg(feature = "postgres")]
            Address::Postgres(sqlx::postgres::PgConnectOptions::new_without_pgpass()),
            #[cfg(feature = "mysql")]
            Address::MySql(sqlx::mysql::MySqlConnectOptions::new()),
        ];

        Self(first)
    }
}

impl fmt::Debug for DatabaseUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DatabaseUrl(hidden)")
    }
}

/// The connections to the database, for the queries that a [`Table`](crate::Table) cannot write: match it, and give the
/// pool to sqlx. It has a case for each database whose feature is enabled.
#[derive(Debug, Clone)]
pub enum Pool {
    /// A file of `SQLite`, on a disk of this computer: copy it with `VACUUM INTO`.
    #[cfg(feature = "sqlite")]
    Sqlite(sqlx::SqlitePool),
    /// A server of `PostgreSQL`.
    #[cfg(feature = "postgres")]
    Postgres(sqlx::PgPool),
    /// A server of `MySQL` or `MariaDB`.
    #[cfg(feature = "mysql")]
    MySql(sqlx::MySqlPool),
}

impl Pool {
    /// A pool that connects with its first query.
    pub(crate) fn new(DatabaseUrl(address): &DatabaseUrl, limits: Limits) -> Self {
        match address.clone() {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(options) => Self::Sqlite(logged(options, limits.most)),
            #[cfg(feature = "sqlite")]
            Address::Memory(options) => Self::Sqlite(lasting(options)),
            #[cfg(feature = "postgres")]
            Address::Postgres(options) => Self::Postgres(server::postgres(options, limits)),
            #[cfg(feature = "mysql")]
            Address::MySql(options) => Self::MySql(server::mysql(options, limits)),
        }
    }

    /// Tells whether the database answers now.
    ///
    /// # Errors
    ///
    /// When it does not.
    pub async fn ping(&self) -> Result<(), StorageError> {
        let answered = match self {
            // A connection to a file is never lost: only a read tells that the file is a database.
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => sqlx::raw_sql("PRAGMA schema_version").execute(pool).await.map(drop),
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => ping(pool).await,
            #[cfg(feature = "mysql")]
            Self::MySql(pool) => ping(pool).await,
        };

        Ok(answered?)
    }

    /// Applies the migrations that are not applied yet, such as those of `sqlx::migrate!("src/database/migrations")`.
    /// `DATABASE_TIMEOUT` does not limit them, but the queries of a table wait behind the migration that waits for it.
    /// In `PostgreSQL`, one that waits for 5 seconds for a table that a transaction holds fails: run it again later, or
    /// start it with `SET LOCAL lock_timeout = 0`. Only `CREATE INDEX CONCURRENTLY`, `DROP` and `REINDEX` alike,
    /// waits for as long as it takes, beside the queries. In `MySQL`, every one waits: let no long transaction run.
    ///
    /// `MySQL` keeps what a failed migration already changed, and refuses the next ones as partially applied: undo it,
    /// then `DELETE FROM _sqlx_migrations WHERE success = 0`. Write one statement for each file to undo nothing.
    ///
    /// # Errors
    ///
    /// When a migration fails, or one that was applied has changed since.
    pub async fn migrate(&self, migrations: &Migrator) -> Result<(), StorageError> {
        let migrated = match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => migrations.run(pool).await,
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => migrations::migrate_postgres(pool, migrations).await,
            #[cfg(feature = "mysql")]
            Self::MySql(pool) => migrations::migrate_mysql(pool, migrations).await,
        };

        Ok(migrated.map_err(sqlx::Error::from)?)
    }

    /// The versions of the migrations that the database has applied, with when.
    ///
    /// # Errors
    ///
    /// When the database cannot be read.
    pub async fn applied(&self, migrations: &Migrator) -> Result<BTreeMap<i64, DateTime>, StorageError> {
        let table = &migrations.table_name;
        let applied = on_engine!(Self, self, |pool| versions(&mut *pool.acquire().await?, table).await);

        Ok(applied.map_err(sqlx::Error::from)?)
    }
}

/// The versions in the table where sqlx keeps them, created when it is missing.
async fn versions<C>(connection: &mut C, table: &str) -> Result<BTreeMap<i64, DateTime>, MigrateError>
where
    C: Migrate + Connection + Send,
    for<'own> &'own mut C: Executor<'own, Database = C::Database>,
    for<'row> (i64, DateTime): FromRow<'row, <C::Database as sqlx::Database>::Row>,
    <C::Database as sqlx::Database>::Arguments: IntoArguments<C::Database>,
{
    connection.ensure_migrations_table(table).await?;
    // The name of the table is that of the project, not of a client.
    let applied = AssertSqlSafe(format!("SELECT version, installed_on FROM {table}"));

    Ok(query_as(applied).fetch_all(connection).await?.into_iter().collect())
}

fn pool<D: sqlx::Database>(most: u32) -> PoolOptions<D> {
    PoolOptions::new().max_connections(most).acquire_timeout(ACQUIRE_TIMEOUT)
}

/// The error of a query of the application, answered as that of a table: see [`StorageError`].
impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        StorageError::from(error).into()
    }
}

#[cfg(test)]
mod tests {
    use super::{DatabaseUrl, DatabaseUrlError, refused};

    #[test]
    fn names_the_feature_that_an_address_needs() {
        let reasons = ["sqlite", "postgresql", "mariadb", "redis"].map(refused);

        assert_eq!(
            reasons,
            [
                DatabaseUrlError::Disabled("sqlite"),
                DatabaseUrlError::Disabled("postgres"),
                DatabaseUrlError::Disabled("mysql"),
                DatabaseUrlError::Malformed,
            ]
        );
    }

    #[test]
    fn names_the_database_of_a_server_only() {
        assert_eq!(DatabaseUrl::default().name(), "");
    }
}
