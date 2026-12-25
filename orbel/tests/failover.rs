//! A server that stops writing while its connections go on, as the one that a failover replaced.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use axum::response::IntoResponse;
use orbel::testing::Client;
use orbel::{App, Config, Pool, Problem, StatusCode, Storage, StorageError};
use serde_json::{Value, json};
use sqlx::raw_sql;
use tempfile::NamedTempFile;
use tokio::time::sleep;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// More than a connection stays with a server that only reads.
const RENEWED: Duration = Duration::from_millis(1100);

/// How a server stops writing, then writes again.
struct Switch {
    stop: &'static str,
    /// What a new connection reaches, once the name of the database is that of another server.
    start: Option<&'static str>,
}

/// The connection alone stops: a new one writes.
const POSTGRES: Switch = Switch { stop: "SET default_transaction_read_only = on", start: None };
const MYSQL: Switch = Switch { stop: "SET GLOBAL read_only = ON", start: Some("SET GLOBAL read_only = OFF") };

/// The servers that `TEST_DATABASES` names, as in `databases.rs`. Without it, a test checks nothing.
fn servers() -> Vec<String> {
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();

    named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned())).collect()
}

/// An API of one connection.
fn open(url: &str) -> Outcome<App> {
    let variables = [("DATABASE_URL", url), ("DATABASE_MAX_CONNECTIONS", "1")];

    Ok(App::new(Config::from_variables(&variables.into_iter().collect())?))
}

async fn run(storage: &Storage, statement: &'static str) -> Result<(), StorageError> {
    let ran = match storage.pool()? {
        Pool::Sqlite(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::Postgres(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::MySql(pool) => raw_sql(statement).execute(pool).await.map(drop),
    };

    Ok(ran?)
}

/// The number of the connection in its server.
async fn connection(storage: &Storage) -> Outcome<i64> {
    Ok(match storage.pool()? {
        Pool::Sqlite(_) => return Err("not a server".into()),
        Pool::Postgres(pool) => sqlx::query_scalar("SELECT pg_backend_pid()::bigint").fetch_one(pool).await?,
        Pool::MySql(pool) => sqlx::query_scalar("SELECT CAST(CONNECTION_ID() AS SIGNED)").fetch_one(pool).await?,
    })
}

/// The API of an account that `read_only` stops in `MySQL`, which it never does for an administrator.
async fn of_a_project(url: &str, admin: &Storage) -> Outcome<App> {
    if url.starts_with("postgres") {
        return open(url);
    }

    run(admin, "CREATE USER IF NOT EXISTS failover@'%' IDENTIFIED BY 'failover'").await?;
    run(admin, "GRANT ALL ON orbel.* TO failover@'%'").await?;
    let (_, server) = url.split_once('@').ok_or("an address without a user")?;

    open(&format!("mysql://failover:failover@{server}"))
}

/// A statement that another option than `read_only` refuses, with the same number in `MySQL`: only the code can end it.
async fn refuses_for_another_reason(storage: &Storage) -> Outcome<()> {
    if let Pool::MySql(_) = storage.pool()? {
        let refused = run(storage, "SELECT 1 INTO OUTFILE '/orbel'").await.err().ok_or("it writes a file")?;

        assert_eq!(answer(refused), (StatusCode::INTERNAL_SERVER_ERROR, false));
    }

    Ok(())
}

/// The status of the answer to the error, and whether it tells when to try again.
fn answer(error: StorageError) -> (StatusCode, bool) {
    let response = Problem::from(error).into_response();

    (response.status(), response.headers().contains_key("retry-after"))
}

async fn is_ready_with(client: &Client, told: &Value) -> Outcome<()> {
    let ready = client.get("/ready").await?;

    assert_eq!((ready.status(), &ready.at("/data")?), (StatusCode::OK, told));
    Ok(())
}

/// An API, and the server that it is about to leave.
struct Failover {
    client: Client,
    storage: Storage,
    admin: Storage,
    switch: &'static Switch,
}

impl Failover {
    async fn new(url: &str) -> Outcome<Self> {
        let admin = open(url)?.storage().clone();
        let app = of_a_project(url, &admin).await?;
        let storage = app.storage().clone();
        let switch = if url.starts_with("postgres") { &POSTGRES } else { &MYSQL };
        let failover = Self { client: Client::of(app.build()?), storage, admin, switch };
        // A test that failed may have left the server stopped.
        failover.lets_write().await?;
        run(&failover.storage, "CREATE TABLE IF NOT EXISTS failovers (id INT)").await?;

        Ok(failover)
    }

    /// The name of the database is that of a server that writes.
    async fn lets_write(&self) -> Result<(), StorageError> {
        match self.switch.start {
            Some(start) => run(&self.admin, start).await,
            None => Ok(()),
        }
    }

    /// The API stays ready for its reads, and refuses its writes for a moment.
    async fn stops(&self) -> Outcome<()> {
        is_ready_with(&self.client, &json!({ "status": "ok" })).await?;
        run(if self.switch.start.is_some() { &self.admin } else { &self.storage }, self.switch.stop).await?;
        let refused = run(&self.storage, "INSERT INTO failovers VALUES (1)").await.err().ok_or("it writes")?;

        assert_eq!(answer(refused), (StatusCode::SERVICE_UNAVAILABLE, true));
        is_ready_with(&self.client, &json!({ "status": "ok", "database": "read_only" })).await?;
        is_ready_with(&self.client, &json!({ "status": "ok", "database": "read_only" })).await
    }

    /// The next use of the connection closes it, and the API writes through a new one.
    async fn starts(&self) -> Outcome<()> {
        sleep(RENEWED).await;
        let left = connection(&self.storage).await?;
        self.lets_write().await?;

        assert_ne!(connection(&self.storage).await?, left);
        run(&self.storage, "INSERT INTO failovers VALUES (2)").await?;
        is_ready_with(&self.client, &json!({ "status": "ok" })).await
    }
}

#[tokio::test]
async fn leaves_a_server_that_stopped_writing() -> Outcome<()> {
    let log = NamedTempFile::new()?;
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(Arc::new(log.reopen()?));
    let _guard = tracing::subscriber::set_default(subscriber.finish());

    for url in servers() {
        let failover = Failover::new(&url).await?;
        failover.stops().await?;
        failover.starts().await?;
        refuses_for_another_reason(&failover.admin).await?;
    }

    // Four calls of `/ready` for each server, and a line for each of its two changes.
    let lines = std::fs::read_to_string(log.path())?;
    assert_eq!(lines.matches("the database only reads").count(), servers().len(), "{lines}");
    assert_eq!(lines.matches("the database accepts writes again").count(), servers().len(), "{lines}");

    Ok(())
}
