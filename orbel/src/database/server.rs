use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "postgres")]
use crc::{CRC_32_ISO_HDLC, Crc};
use sqlx::migrate::{Migrate, MigrateError, Migrator};
#[cfg(feature = "mysql")]
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlPool};
use sqlx::pool::{PoolConnectionMetadata, PoolOptions};
#[cfg(feature = "postgres")]
use sqlx::postgres::{PgConnectOptions, PgPool};
#[cfg(feature = "mysql")]
use sqlx::{AssertSqlSafe, Executor};
use sqlx::{Connection, Database, Pool, raw_sql};
#[cfg(feature = "postgres")]
use sqlx::{PgConnection, query_scalar};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use super::limits::MARGIN;
use super::replica::Server;
use super::{Address, DatabaseUrl, Limits, pool};

/// The options of the connections of a database.
type Options<D> = <<D as Database>::Connection as Connection>::Options;

/// How long the connection of a request that left may take to come back: its statement still runs, or the network lost
/// it.
const PATIENCE: Duration = Duration::from_secs(2);
/// The longest wait for a statement that has no limit.
const LONGEST: Duration = Duration::from_secs(30);
/// How long a connection stays with a server that only reads. A new one may reach the server that writes since a
/// failover; while there is none, the pool renews its connections no more often than that.
const RENEWAL: Duration = Duration::from_secs(1);

/// What `PostgreSQL` runs a migration with: no limit of its time, but one of the wait for a table that a transaction
/// holds, as every query of this table would wait behind the migration.
#[cfg(feature = "postgres")]
const UNLIMITED: &str = "SET statement_timeout = 0";
#[cfg(feature = "postgres")]
const IMPATIENT: &str = "SET lock_timeout = '5s'";
/// How often a server asks whether the migrations of another one have ended.
#[cfg(feature = "postgres")]
const TURN: Duration = Duration::from_millis(200);
/// What makes `PostgreSQL` refuse the writes of a connection to a replica.
#[cfg(feature = "postgres")]
const READ_ONLY: (&str, &str) = ("default_transaction_read_only", "on");
/// No limit of the time either for `MySQL`, whose comment `MariaDB` skips, and for `MariaDB`, whose comment `MySQL`
/// skips.
#[cfg(feature = "mysql")]
const MIGRATING: &str = "SET /*!50708 SESSION max_execution_time = 0, */ /*M! SESSION max_statement_time = 0, */ \
                         SESSION innodb_lock_wait_timeout = DEFAULT";

/// A pool whose server stops a statement that runs for too long. A limit in the address, such as
/// `?options=-c statement_timeout=5000`, wins.
#[cfg(feature = "postgres")]
pub(super) fn postgres(options: PgConnectOptions, limits: Limits) -> PgPool {
    let options = limited(options, limits.statement);

    returning(limits).connect_lazy_with(if limits.is_read_only { options.options([READ_ONLY]) } else { options })
}

/// The options with the limit. Without one, they stay as they are: `PgBouncer` refuses even empty parameters.
#[cfg(feature = "postgres")]
fn limited(options: PgConnectOptions, limit: Duration) -> PgConnectOptions {
    if limit.is_zero() || is_limited(&options) {
        return options;
    }

    options.options([("statement_timeout", limit.as_millis())])
}

/// Tells whether the address has a limit of its own.
#[cfg(feature = "postgres")]
pub(super) fn is_limited(options: &PgConnectOptions) -> bool {
    options.get_options().is_some_and(|given| given.contains("statement_timeout"))
}

/// A pool whose connections start with the settings of the limits.
#[cfg(feature = "mysql")]
pub(super) fn mysql(options: MySqlConnectOptions, limits: Limits) -> MySqlPool {
    let settings = settings(limits);

    if settings.is_empty() {
        return returning(limits).connect_lazy_with(options);
    }

    let ready = returning(limits).after_connect(move |connection: &mut MySqlConnection, _| {
        let settings = AssertSqlSafe(settings.clone());

        Box::pin(async move { connection.execute(raw_sql(settings)).await.map(drop) })
    });

    ready.connect_lazy_with(options)
}

/// What makes the server refuse the writes to a replica, and stop a `SELECT` that runs for too long, any statement in
/// `MariaDB`, and any wait for a row that another transaction holds.
#[cfg(feature = "mysql")]
fn settings(limits: Limits) -> String {
    let seconds = limits.statement.as_secs();
    let access = limits.is_read_only.then(|| String::from("SET SESSION TRANSACTION READ ONLY"));
    let limit = (seconds > 0).then(|| {
        format!(
            "SET /*!50708 SESSION max_execution_time = {seconds}000, */ \
             /*M! SESSION max_statement_time = {seconds}, */ SESSION innodb_lock_wait_timeout = {seconds}"
        )
    });

    access.into_iter().chain(limit).collect::<Vec<_>>().join("; ")
}

/// The options of a pool that waits for the end of a statement only as [`Abandoned`] says, and that leaves a server
/// that stopped writing, but for a replica.
fn returning<D: Database>(limits: Limits) -> PoolOptions<D>
where
    D::Connection: Server,
{
    let abandoned = Abandoned::new(limits);
    let stays = move |known: PoolConnectionMetadata| limits.is_read_only || known.age < RENEWAL;

    pool(limits.most).after_release(move |connection, known| {
        let leaving = abandoned.clone().leave(connection);

        Box::pin(async move { Ok(leaving.await? || stays(known)) })
    })
}

/// The statements whose request left before their answer, which the server goes on with.
///
/// A connection that does not come back soon is closed, so that a few slow statements, or a network that broke, do not
/// hold the whole pool. The server may still run its statement for the time of its limit: until then it has a place,
/// and there are as many places as connections in the pool. Without a place, a connection is waited for until the
/// server stops the statement.
#[derive(Debug, Clone)]
struct Abandoned {
    places: Arc<Semaphore>,
    /// How long the statement of a closed connection may still run.
    limit: Duration,
}

impl Abandoned {
    fn new(limits: Limits) -> Self {
        let limit = if limits.statement.is_zero() { LONGEST } else { limits.statement };

        Self { places: Arc::new(Semaphore::new(limits.most as usize)), limit }
    }

    /// Tells whether the server of the connection writes, once it answers, or fails, which closes the connection.
    async fn leave<C: Server>(self, connection: &mut C) -> sqlx::Result<bool> {
        let mut answer = pin!(connection.writes());

        if let Ok(answered) = timeout(PATIENCE, &mut answer).await {
            return answered;
        }

        if let Ok(place) = self.places.try_acquire_owned() {
            tokio::spawn(async move {
                sleep(self.limit).await;
                drop(place);
            });

            return Err(sqlx::Error::PoolTimedOut);
        }

        timeout(self.limit + MARGIN, answer).await.map_err(|_| sqlx::Error::PoolTimedOut)?
    }
}

/// Runs the migrations on a connection of their own. It first takes the lock that `sqlx` takes again, once more, before
/// it migrates: the wait for the migrations of another server, in [`turn`], has no limit. Nor has that for a table when
/// a migration runs without a transaction: `CREATE INDEX CONCURRENTLY` that gives up leaves an invalid index.
#[cfg(feature = "postgres")]
pub(super) async fn migrate_postgres(shared: &PgPool, migrations: &Migrator) -> Result<(), MigrateError> {
    let own = alone(shared);
    let mut connection = own.acquire().await?;
    raw_sql(UNLIMITED).execute(&mut *connection).await?;

    if migrations.locking {
        turn(&mut connection).await?;
    }

    if migrations.iter().all(|migration| !migration.no_tx) {
        raw_sql(IMPATIENT).execute(&mut *connection).await?;
    }

    drop(connection);
    finish(own, migrations).await
}

/// Waits for the lock of the migrations between two statements, never inside one: `CREATE INDEX CONCURRENTLY` waits for
/// the statements of every other connection, and `PostgreSQL` stops it when one of them waits for its lock.
#[cfg(feature = "postgres")]
async fn turn(connection: &mut PgConnection) -> sqlx::Result<()> {
    let name: String = query_scalar("SELECT current_database()").fetch_one(&mut *connection).await?;

    while !query_scalar("SELECT pg_try_advisory_lock($1)").bind(lock_of(&name)).fetch_one(&mut *connection).await? {
        sleep(TURN).await;
    }

    Ok(())
}

/// The lock that `sqlx`, which does not share it, takes to migrate the database of this name.
#[cfg(feature = "postgres")]
fn lock_of(database: &str) -> i64 {
    0x3d32_ad9e * i64::from(Crc::<u32>::new(&CRC_32_ISO_HDLC).checksum(database.as_bytes()))
}

/// Runs the migrations on a connection of their own. One that gave up on a table would leave the mark of a partial
/// migration, which stops the next ones: it waits. The lock that `sqlx` takes has a wait of its own, without a limit.
#[cfg(feature = "mysql")]
pub(super) async fn migrate_mysql(shared: &MySqlPool, migrations: &Migrator) -> Result<(), MigrateError> {
    let own = alone(shared);
    raw_sql(MIGRATING).execute(&mut *own.acquire().await?).await?;

    finish(own, migrations).await
}

/// A pool like this one, of a single connection that lasts: it keeps its settings and its lock.
fn alone<D: Database>(shared: &Pool<D>) -> Pool<D> {
    let options = Options::<D>::clone(&shared.connect_options());

    shared
        .options()
        .clone()
        .min_connections(0)
        .max_connections(1)
        .max_lifetime(None)
        .idle_timeout(None)
        .connect_lazy_with(options)
}

/// Runs the migrations, then closes the pool, which gives up its locks.
async fn finish<D: Database>(own: Pool<D>, migrations: &Migrator) -> Result<(), MigrateError>
where
    D::Connection: Migrate,
{
    let migrated = migrations.run(&own).await;
    own.close().await;

    migrated
}

pub(super) async fn ping<D: Database>(pool: &Pool<D>) -> sqlx::Result<()> {
    pool.acquire().await?.ping().await
}

/// The name of the database of the tests, beside that of the project.
pub(super) fn beside(name: Option<&str>) -> String {
    format!("{}_test", name.unwrap_or_default())
}

impl DatabaseUrl {
    /// The name of the database, on a server.
    pub(crate) fn name(&self) -> &str {
        let name = match &self.0 {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(_) | Address::Memory(_) => None,
            #[cfg(feature = "postgres")]
            Address::Postgres(options) => options.get_database(),
            #[cfg(feature = "mysql")]
            Address::MySql(options) => options.get_database(),
        };

        name.unwrap_or_default()
    }
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use std::time::Duration;

    use sqlx::postgres::PgConnectOptions;

    use super::limited;

    #[test]
    fn leaves_the_options_without_a_limit_as_they_are() {
        let options = |limit| limited(PgConnectOptions::new_without_pgpass(), Duration::from_secs(limit));

        assert_eq!(options(0).get_options(), None);
        assert_eq!(options(2).get_options(), Some("-c statement_timeout=2000"));
    }
}
