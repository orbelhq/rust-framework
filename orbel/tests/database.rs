//! The database that is down, busy or that refuses a query, as a client reads it.

use std::error::Error;
use std::io::ErrorKind;
use std::time::Duration;

use axum::response::IntoResponse;
use orbel::testing::{Answer, Client};
use orbel::{App, Config, Database, NoContent, Problem, Result, Router, Secret, State, StatusCode, Storage};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteConnectOptions;
use tempfile::TempDir;
use tokio::time::Instant;

type Outcome<T> = std::result::Result<T, Box<dyn Error>>;

async fn broken() -> Result<NoContent> {
    Err(sqlx::Error::Protocol(String::from("secret detail")))?
}

/// Writes the only row that the table can have.
async fn write(State(pool): State<SqlitePool>) -> Result<NoContent> {
    sqlx::query("INSERT INTO locks (id) VALUES (1)").execute(&pool).await?;

    Ok(NoContent)
}

/// The pool of a new database with an empty table, where a writer does not wait for another.
async fn pool(folder: &TempDir) -> sqlx::Result<SqlitePool> {
    let file = SqliteConnectOptions::new().filename(folder.path().join("api.sqlite")).create_if_missing(true);
    let pool = SqlitePool::connect_with(file.busy_timeout(Duration::ZERO)).await?;
    sqlx::query("CREATE TABLE locks (id INTEGER PRIMARY KEY CHECK (id < 9))").execute(&pool).await?;

    Ok(pool)
}

fn client(pool: &SqlitePool) -> Outcome<Client> {
    let routes = Router::new().post("/locks", write).with_state(pool.clone()).get("/broken", broken);
    let storage = Storage::Database(Database::Sqlite(pool.clone()));

    Ok(Client::new(App::new(Config::default()).routes(routes).ready(&storage).build()?))
}

fn assert_unavailable(refused: &Answer) -> Outcome<()> {
    assert_eq!((refused.status(), refused.header("retry-after")), (StatusCode::SERVICE_UNAVAILABLE, Some("1")));
    assert_eq!(refused.at("/detail")?, "The API is busy. Try again in a moment.");
    Ok(())
}

#[tokio::test]
async fn answers_the_conflict_of_a_query_of_the_application() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let client = client(&pool(&folder).await?)?;

    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::NO_CONTENT);
    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::CONFLICT);
    Ok(())
}

#[tokio::test]
async fn asks_to_retry_while_another_writer_has_the_database() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let pool = pool(&folder).await?;
    let client = client(&pool)?;
    let writer = pool.begin_with("BEGIN IMMEDIATE").await?;

    assert_unavailable(&client.post("/locks", &json!({})).await?)?;
    writer.rollback().await?;
    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn is_ready_while_its_database_answers() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let pool = pool(&folder).await?;
    let client = client(&pool)?;
    assert_eq!(client.get("/ready").await?.at("/data/status")?, "ok");
    Ok(())
}

#[tokio::test]
async fn is_alive_but_not_ready_without_its_database() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let pool = pool(&folder).await?;
    let client = client(&pool)?;
    pool.close().await;

    let down = client.get("/ready").await?;
    assert_eq!(
        (down.status(), down.at("/detail")?),
        (StatusCode::SERVICE_UNAVAILABLE, json!("The database does not answer."))
    );
    assert_eq!(client.get("/health").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn is_always_ready_with_json_files() -> Outcome<()> {
    let ready = Client::new(App::new(Config::default()).ready(&Storage::json("missing")).build()?);
    let silent = Client::new(App::new(Config::default()).build()?);

    assert_eq!(ready.get("/ready").await?.status(), StatusCode::OK);
    assert_eq!(ready.post("/ready", &json!({})).await?.header("allow"), Some("GET,HEAD"));
    assert_eq!(silent.get("/ready").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn waits_30_seconds_for_a_server_that_starts() {
    let started = Instant::now();
    let refused = Database::connect(&Secret::new("postgres://orbel@127.0.0.1:1/orbel")).await;

    assert!(refused.is_err());
    assert_eq!(started.elapsed().as_secs(), 30);
}

#[tokio::test]
async fn keeps_a_log_beside_the_file_of_sqlite() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let url = Secret::new(format!("sqlite:{}", folder.path().join("api.sqlite").display()));
    let Database::Sqlite(pool) = Database::connect(&url).await? else { return Err("not SQLite".into()) };
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode").fetch_one(&pool).await?;

    assert_eq!((mode.as_str(), pool.options().get_acquire_timeout()), ("wal", Duration::from_secs(3)));
    Ok(())
}

/// The change may be made: a client must not send it again by itself.
#[tokio::test]
async fn does_not_ask_to_retry_when_the_connection_breaks() {
    let broken = sqlx::Error::from(std::io::Error::from(ErrorKind::UnexpectedEof));
    let refused = Problem::from(broken).into_response();

    assert_eq!((refused.status(), refused.headers().get("retry-after")), (StatusCode::SERVICE_UNAVAILABLE, None));
}

/// A value that the validation let through is a mistake of the API, not a conflict of the client.
#[tokio::test]
async fn reports_a_wrong_value_as_its_own_mistake() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let refused = sqlx::query("INSERT INTO locks (id) VALUES (9)").execute(&pool(&folder).await?).await;

    assert_eq!(refused.err().map(|error| Problem::from(error).status()), Some(StatusCode::INTERNAL_SERVER_ERROR));
    Ok(())
}

#[tokio::test]
async fn hides_any_other_error() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let failed = client(&pool(&folder).await?)?.get("/broken").await?;

    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(failed.json::<Value>()?.get("detail"), None);
    Ok(())
}
