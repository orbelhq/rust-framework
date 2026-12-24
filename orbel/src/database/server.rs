use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "mysql")]
use sqlx::AssertSqlSafe;
#[cfg(feature = "mysql")]
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlPool};
use sqlx::pool::PoolOptions;
#[cfg(feature = "postgres")]
use sqlx::postgres::{PgConnectOptions, PgPool};
use sqlx::{Connection, Database, Executor, Pool, raw_sql};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use super::{Address, DatabaseUrl, Limits, pool};

/// The options of the connections of a database.
type Options<D> = <<D as Database>::Connection as Connection>::Options;

/// How long the connection of a request that left may take to come back: its statement still runs, or the network lost
/// it.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long a server may take to stop a statement at its limit.
const MARGIN: Duration = Duration::from_secs(5);
/// The longest wait for a statement that has no limit.
const LONGEST: Duration = Duration::from_secs(30);

/// What takes its limit away from a connection of `PostgreSQL`.
#[cfg(feature = "postgres")]
pub(super) const POSTGRES: &str = "SET statement_timeout = 0";
/// The same for `MySQL`, whose comment `MariaDB` skips, and for `MariaDB`, whose comment `MySQL` skips.
#[cfg(feature = "mysql")]
pub(super) const MYSQL: &str = "SET /*!50708 SESSION max_execution_time = 0, */ \
                                /*M! SESSION max_statement_time = 0, */ SESSION innodb_lock_wait_timeout = DEFAULT";

/// A pool whose server stops a statement that runs for too long. A limit in the address, such as
/// `?options=-c statement_timeout=5000`, wins.
#[cfg(feature = "postgres")]
pub(super) fn postgres(options: PgConnectOptions, limits: Limits) -> PgPool {
    returning(limits).connect_lazy_with(limited(options, limits.statement))
}

/// The options with the limit. Without one, they stay as they are: `PgBouncer` refuses even empty parameters.
#[cfg(feature = "postgres")]
fn limited(options: PgConnectOptions, limit: Duration) -> PgConnectOptions {
    let is_limited = options.get_options().is_some_and(|given| given.contains("statement_timeout"));

    if limit.is_zero() || is_limited {
        return options;
    }

    options.options([("statement_timeout", limit.as_millis())])
}

/// A pool whose server stops a `SELECT` that runs for too long, any statement in `MariaDB`, and any wait for a row that
/// another transaction holds.
#[cfg(feature = "mysql")]
pub(super) fn mysql(options: MySqlConnectOptions, limits: Limits) -> MySqlPool {
    let seconds = limits.statement.as_secs();

    if seconds == 0 {
        return returning(limits).connect_lazy_with(options);
    }

    let limit = format!(
        "SET /*!50708 SESSION max_execution_time = {seconds}000, */ /*M! SESSION max_statement_time = {seconds}, */ \
         SESSION innodb_lock_wait_timeout = {seconds}"
    );
    let limited = returning(limits).after_connect(move |connection: &mut MySqlConnection, _| {
        let limit = AssertSqlSafe(limit.clone());

        Box::pin(async move { connection.execute(raw_sql(limit)).await.map(drop) })
    });

    limited.connect_lazy_with(options)
}

/// The options of a pool that waits for the end of a statement only as [`Abandoned`] says.
fn returning<D: Database>(limits: Limits) -> PoolOptions<D> {
    let abandoned = Abandoned::new(limits);

    pool(limits.most).after_release(move |connection, _| Box::pin(abandoned.clone().leave(connection)))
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

    /// Lets the connection back in the pool once it answers, or fails, which closes it.
    async fn leave<C: Connection>(self, connection: &mut C) -> sqlx::Result<bool> {
        let mut answer = pin!(connection.ping());

        if let Ok(answered) = timeout(PATIENCE, &mut answer).await {
            return answered.map(|()| true);
        }

        if let Ok(place) = self.places.try_acquire_owned() {
            tokio::spawn(async move {
                sleep(self.limit).await;
                drop(place);
            });

            return Err(sqlx::Error::PoolTimedOut);
        }

        timeout(self.limit + MARGIN, answer).await.map_err(|_| sqlx::Error::PoolTimedOut)?.map(|()| true)
    }
}

/// A pool like this one, whose only connection has no limit: a migration may last, and may wait for that of another
/// server.
pub(super) async fn unlimited<D: Database>(shared: &Pool<D>, free: &'static str) -> sqlx::Result<Pool<D>>
where
    for<'own> &'own mut D::Connection: Executor<'own, Database = D>,
{
    let options = Options::<D>::clone(&shared.connect_options());
    let own = shared.options().clone().min_connections(0).max_connections(1).connect_lazy_with(options);
    raw_sql(free).execute(&mut *own.acquire().await?).await?;

    Ok(own)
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
