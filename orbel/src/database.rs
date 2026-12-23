use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::mysql::MySqlConnectOptions;
use sqlx::pool::PoolOptions;
use sqlx::postgres::PgConnectOptions;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{
    AssertSqlSafe, Connection, Executor, FromRow, IntoArguments, MySqlPool, PgPool, SqlitePool, query_as, raw_sql,
};
use tokio::time::sleep;

use crate::date_time::DateTime;
use crate::file;
use crate::problem::Problem;
use crate::storage::{StorageError, is_busy};

/// How long a request waits for a connection of the pool.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);

/// The address of a database: `sqlite:storage/database.sqlite`, `postgres://...` or `mysql://...`.
///
/// Its password never reaches a log.
///
/// ```
/// use orbel::DatabaseUrl;
///
/// assert!("postgres://user:password@localhost/shop".parse::<DatabaseUrl>().is_ok());
/// assert!("redis://localhost".parse::<DatabaseUrl>().is_err());
/// ```
#[derive(Clone)]
pub struct DatabaseUrl(Address);

#[derive(Clone)]
enum Address {
    Sqlite(SqliteConnectOptions),
    /// An `SQLite` database without a file, which lasts as long as its connection.
    Memory(SqliteConnectOptions),
    Postgres(PgConnectOptions),
    MySql(MySqlConnectOptions),
}

/// The text is the address of no database that this crate knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the address of a database starts with `sqlite:`, `postgres:` or `mysql:`")]
pub struct DatabaseUrlError;

impl FromStr for DatabaseUrl {
    type Err = DatabaseUrlError;

    fn from_str(text: &str) -> Result<Self, DatabaseUrlError> {
        let address = match text.split(':').next() {
            Some("sqlite") => text.parse().map(|options| sqlite(text, options)),
            Some("postgres" | "postgresql") => text.parse().map(Address::Postgres),
            Some("mysql" | "mariadb") => text.parse().map(Address::MySql),
            _ => return Err(DatabaseUrlError),
        };

        address.map(Self).map_err(|_| DatabaseUrlError)
    }
}

fn sqlite(text: &str, options: SqliteConnectOptions) -> Address {
    if text.contains(":memory:") || text.contains("mode=memory") {
        return Address::Memory(options);
    }

    Address::Sqlite(options.create_if_missing(true))
}

impl DatabaseUrl {
    /// The database of the tests: in memory for `SQLite`, and `shop_test` beside `shop` on a server, with the same user
    /// and the same options.
    pub(crate) fn of_tests(&self) -> Self {
        let beside = |name: Option<&str>| format!("{}_test", name.unwrap_or_default());

        Self(match &self.0 {
            Address::Sqlite(_) | Address::Memory(_) => Address::Memory(SqliteConnectOptions::new().in_memory(true)),
            Address::Postgres(options) => Address::Postgres(options.clone().database(&beside(options.get_database()))),
            Address::MySql(options) => Address::MySql(options.clone().database(&beside(options.get_database()))),
        })
    }

    /// The name of the database, on a server.
    pub(crate) fn name(&self) -> &str {
        let name = match &self.0 {
            Address::Sqlite(_) | Address::Memory(_) => None,
            Address::Postgres(options) => options.get_database(),
            Address::MySql(options) => options.get_database(),
        };

        name.unwrap_or_default()
    }

    /// From where the tables can be erased. `MySQL` erases the whole database: whoever connects to it meanwhile is
    /// refused, so this is another one, that every user can open.
    pub(crate) fn outside(&self) -> Self {
        Self(match &self.0 {
            Address::MySql(options) => Address::MySql(options.clone().database("information_schema")),
            address => address.clone(),
        })
    }
}

impl Default for DatabaseUrl {
    /// `sqlite:storage/database.sqlite`.
    fn default() -> Self {
        let options = SqliteConnectOptions::new().filename("storage/database.sqlite");

        Self(sqlite("", options))
    }
}

impl fmt::Debug for DatabaseUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DatabaseUrl(hidden)")
    }
}

/// The connections to the database, for the queries that a [`Table`](crate::Table) cannot write: match it, and give the
/// pool to sqlx.
#[derive(Debug, Clone)]
pub enum Pool {
    /// A file of `SQLite`, on a disk of this computer: copy it with `VACUUM INTO`.
    Sqlite(SqlitePool),
    /// A server of `PostgreSQL`.
    Postgres(PgPool),
    /// A server of `MySQL` or `MariaDB`.
    MySql(MySqlPool),
}

impl Pool {
    /// A pool that connects with its first query.
    pub(crate) fn new(DatabaseUrl(address): &DatabaseUrl, most: u32) -> Self {
        match address.clone() {
            Address::Sqlite(options) => Self::Sqlite(logged(in_a_folder(options), most)),
            Address::Memory(options) => Self::Sqlite(lasting(options)),
            Address::Postgres(options) => Self::Postgres(lazy(options, most)),
            Address::MySql(options) => Self::MySql(lazy(options, most)),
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
            Self::Sqlite(pool) => raw_sql("PRAGMA schema_version").execute(pool).await.map(drop),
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

    /// The versions of the migrations that the database has applied, with when.
    ///
    /// # Errors
    ///
    /// When the database cannot be read.
    pub async fn applied(&self, migrations: &Migrator) -> Result<BTreeMap<i64, DateTime>, StorageError> {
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

/// The options of the connections of a database.
type Options<D> = <<D as sqlx::Database>::Connection as Connection>::Options;

/// The options, once the folder of the database exists: `SQLite` creates the file alone. When the folder cannot be
/// made, the first connection says so.
fn in_a_folder(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options.get_filename().parent().map(file::create).transpose().map_or_else(drop, drop);

    options
}

fn lazy<D: sqlx::Database>(options: Options<D>, most: u32) -> sqlx::Pool<D> {
    pool(most).connect_lazy_with(options)
}

fn pool<D: sqlx::Database>(most: u32) -> PoolOptions<D> {
    PoolOptions::new().max_connections(most).acquire_timeout(ACQUIRE_TIMEOUT)
}

/// The writes of a file go through a log beside it, so that the reads do not wait for them.
fn logged(options: SqliteConnectOptions, most: u32) -> SqlitePool {
    let logged = pool(most).after_connect(|connection, _| Box::pin(start_log(connection)));

    logged.connect_lazy_with(options)
}

/// `SQLite` refuses at once, without its own wait, some of the processes that ask for the log of a new file together:
/// they ask again, for as long as a request waits for its connection. Any other refusal is left to the first query,
/// which says why: the pool would open the connection again and again.
async fn start_log(connection: &mut SqliteConnection) -> sqlx::Result<()> {
    while let Err(error) = raw_sql("PRAGMA journal_mode = WAL").execute(&mut *connection).await {
        if !error.as_database_error().is_some_and(is_busy) {
            break;
        }

        sleep(Duration::from_millis(1)).await;
    }

    Ok(())
}

/// One connection that never closes: a database in memory ends with it.
fn lasting(options: SqliteConnectOptions) -> SqlitePool {
    pool(1).idle_timeout(None).max_lifetime(None).connect_lazy_with(options)
}

async fn ping<D: sqlx::Database>(pool: &sqlx::Pool<D>) -> sqlx::Result<()> {
    pool.acquire().await?.ping().await
}

/// The error of a query of the application, answered as that of a table: see [`StorageError`].
impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        StorageError::from(error).into()
    }
}
