//! The statements that a server runs for too long.

use std::error::Error;
use std::time::Duration;

use orbel::{Config, Pool, Problem, StatusCode, Storage};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, SqlStr, raw_sql};
use tokio::time::timeout;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// Less than a request waits for a connection of the pool.
const SOON: Duration = Duration::from_millis(2800);

/// What a server calls a long statement, and its limit.
#[derive(Clone, Copy)]
struct Server {
    sleep: &'static str,
    /// A statement without an end, which `MySQL` does not call a sleep.
    count: &'static str,
    limit: &'static str,
}

const POSTGRES: Server = Server {
    sleep: "SELECT pg_sleep(60)",
    count: "SELECT pg_sleep(60)",
    limit: "SELECT setting::bigint AS most FROM pg_settings WHERE name = 'statement_timeout'",
};
const MYSQL: Server = Server {
    sleep: "SELECT SLEEP(60)",
    count: "WITH RECURSIVE digit AS (SELECT 0 AS n UNION ALL SELECT n + 1 FROM digit WHERE n < 900)
            SELECT COUNT(*) FROM digit a, digit b, digit c, digit d WHERE a.n + b.n + c.n = d.n + 0.5",
    limit: "SELECT CAST(@@max_execution_time AS SIGNED) AS most",
};

/// The storage of a pool of one connection, whose statements last this many seconds, and the words of its server.
fn open(url: &str, seconds: &str) -> Outcome<(Storage, Server)> {
    let variables = [("DATABASE_TIMEOUT", seconds), ("DATABASE_MAX_CONNECTIONS", "1"), ("DATABASE_URL", url)];
    let config = Config::from_variables(&variables.into_iter().collect())?;

    Ok((Storage::new(&config), if url.starts_with("postgres") { POSTGRES } else { MYSQL }))
}

/// The status that answers to the statement.
async fn status(storage: &Storage, statement: &'static str) -> Outcome<StatusCode> {
    let ran = match storage.pool()? {
        Pool::Postgres(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::MySql(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::Sqlite(_) => return Err("not a server".into()),
    };

    Ok(ran.err().map_or(StatusCode::OK, |error| Problem::from(error).status()))
}

/// The number that the statement gives.
async fn number(storage: &Storage, statement: &'static str) -> Outcome<i64> {
    Ok(match storage.pool()? {
        Pool::Postgres(pool) => sqlx::query_scalar(statement).fetch_one(pool).await?,
        Pool::MySql(pool) => sqlx::query_scalar(statement).fetch_one(pool).await?,
        Pool::Sqlite(_) => return Err("not a server".into()),
    })
}

/// The addresses of the servers that `TEST_DATABASES` names, as in `databases.rs`. Without it, a test checks nothing.
fn servers() -> Vec<String> {
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();

    named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned())).collect()
}

#[tokio::test]
async fn asks_to_retry_after_a_statement_that_lasts() -> Outcome<()> {
    for url in servers() {
        let (storage, server) = open(&url, "1")?;

        assert_eq!(status(&storage, server.count).await?, StatusCode::SERVICE_UNAVAILABLE, "{}", server.count);
        assert_eq!(number(&storage, server.limit).await?, 1000);
    }

    Ok(())
}

#[tokio::test]
async fn limits_no_statement_when_the_limit_is_0() -> Outcome<()> {
    for url in servers() {
        let (storage, server) = open(&url, "0")?;

        assert_eq!(number(&storage, server.limit).await?, 0);
    }

    Ok(())
}

#[tokio::test]
async fn keeps_the_limit_of_the_address() -> Outcome<()> {
    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        let (storage, server) = open(&format!("{url}?options=-c%20statement_timeout%3D7000"), "1")?;

        assert_eq!(number(&storage, server.limit).await?, 7000);
    }

    Ok(())
}

/// A migration that writes the limit that it runs under.
fn migrations(limit: &str) -> Migrator {
    let statements = format!("DROP TABLE IF EXISTS limits; CREATE TABLE limits AS {limit}");
    let sql: SqlStr = sqlx::SqlSafeStr::into_sql_str(AssertSqlSafe(statements));
    let mut migrations = Migrator::DEFAULT;
    migrations.migrations = vec![Migration::new(1, "limits".into(), MigrationType::Simple, sql, false)].into();
    migrations.table_name = "limit_migrations".into();

    migrations
}

#[tokio::test]
async fn limits_no_migration() -> Outcome<()> {
    for url in servers() {
        let (storage, server) = open(&url, "1")?;
        status(&storage, "DROP TABLE IF EXISTS limit_migrations").await?;
        storage.pool()?.migrate(&migrations(server.limit)).await?;

        assert_eq!(number(&storage, "SELECT most FROM limits").await?, 0);
    }

    Ok(())
}

/// Asks for a statement that lasts, and leaves before its end.
async fn leave(storage: &Storage, server: Server) {
    assert!(timeout(Duration::from_millis(300), status(storage, server.sleep)).await.is_err());
}

/// The first statement that is left gives its connection back before its end. While it still runs, the next one keeps
/// its own: the server never runs more of them than twice the pool.
async fn gives_back(storage: &Storage, server: Server) -> Outcome<()> {
    leave(storage, server).await;
    assert_eq!(timeout(SOON, status(storage, "SELECT 1")).await??, StatusCode::OK);

    leave(storage, server).await;
    assert_eq!(status(storage, "SELECT 1").await?, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(status(storage, "SELECT 1").await?, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn gives_the_connections_of_the_requests_that_left_back() -> Outcome<()> {
    for url in servers() {
        let (storage, server) = open(&url, "4")?;
        gives_back(&storage, server).await?;
    }

    Ok(())
}
