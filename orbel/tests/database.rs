//! The database that is down, busy or that refuses a query, as a client reads it.

use std::error::Error;
use std::fs;
use std::io::ErrorKind;
use std::time::Duration;

use axum::response::IntoResponse;
use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, NoContent, Pool, Problem, Result, Routes, State, StatusCode, Storage, StorageError, StoreError, get,
    post,
};
use serde_json::{Value, json};
use sqlx::{SqlitePool, raw_sql};
use tempfile::TempDir;
use tokio::task::JoinSet;

type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

async fn broken() -> Result<NoContent> {
    Err(sqlx::Error::Protocol(String::from("secret detail")))?
}

/// Writes the only row that the table can have.
async fn write(State(storage): State<Storage>) -> Result<NoContent> {
    sqlx::query("INSERT INTO locks (id) VALUES (1)").execute(sqlite(&storage)?).await?;

    Ok(NoContent)
}

fn sqlite(storage: &Storage) -> std::result::Result<&SqlitePool, StorageError> {
    match storage.pool()? {
        Pool::Sqlite(pool) => Ok(pool),
        _ => Err(StorageError::Finished),
    }
}

/// A new database with an empty table, and a client of its API.
async fn client() -> Outcome<(TempDir, Client)> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("api.sqlite").display().to_string();
    let config = Config { database_url: format!("sqlite:{file}").parse()?, ..Config::default() };
    let routes =
        |app: &App| Routes::new([post("/locks", write), get("/broken", broken)]).with_state(app.storage().clone());
    let client = Client::of(App::new(config).routes(routes).build()?);
    let create = "PRAGMA busy_timeout = 0; CREATE TABLE locks (id INTEGER PRIMARY KEY CHECK (id < 9))";
    raw_sql(create).execute(sqlite(client.api().storage())?).await?;

    Ok((folder, client))
}

fn assert_unavailable(refused: &Answer) -> Outcome<()> {
    assert_eq!((refused.status(), refused.header("retry-after")), (StatusCode::SERVICE_UNAVAILABLE, Some("1")));
    assert_eq!(refused.at("/detail")?, "The API is busy. Try again in a moment.");
    Ok(())
}

#[tokio::test]
async fn answers_the_conflict_of_a_query_of_the_application() -> Outcome<()> {
    let (_folder, client) = client().await?;

    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::NO_CONTENT);
    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::CONFLICT);
    Ok(())
}

/// The writer waits for 5 seconds before it gives up.
#[tokio::test]
async fn asks_to_retry_while_another_writer_has_the_database() -> Outcome<()> {
    let (_folder, client) = client().await?;
    let writer = sqlite(client.api().storage())?.begin_with("BEGIN IMMEDIATE").await?;

    assert_unavailable(&client.post("/locks", &json!({})).await?)?;
    writer.rollback().await?;
    assert_eq!(client.post("/locks", &json!({})).await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn is_ready_while_its_database_answers() -> Outcome<()> {
    let (_folder, client) = client().await?;

    assert_eq!(client.get("/ready").await?.at("/data/status")?, "ok");
    assert_eq!(client.post("/ready", &json!({})).await?.header("allow"), Some("GET,HEAD,OPTIONS"));
    Ok(())
}

#[tokio::test]
async fn is_alive_but_not_ready_without_its_database() -> Outcome<()> {
    let (_folder, client) = client().await?;
    sqlite(client.api().storage())?.close().await;

    let down = client.get("/ready").await?;
    assert_eq!(
        (down.status(), down.at("/detail")?),
        (StatusCode::SERVICE_UNAVAILABLE, json!("The storage is not ready."))
    );
    assert_eq!(client.get("/health").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn does_not_start_without_its_database() -> Outcome<()> {
    let config = Config { database_url: "sqlite:Cargo.toml/api.sqlite".parse()?, ..Config::default() };

    assert!(App::new(config).run().await.is_err());
    Ok(())
}

#[tokio::test]
async fn keeps_a_log_beside_the_file_of_sqlite() -> Outcome<()> {
    let (_folder, client) = client().await?;
    let pool = sqlite(client.api().storage())?;
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode").fetch_one(pool).await?;

    assert_eq!((mode.as_str(), pool.options().get_acquire_timeout()), ("wal", Duration::from_secs(3)));
    assert_eq!(pool.options().get_max_connections(), 25);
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
    let (_folder, client) = client().await?;
    let refused = sqlx::query("INSERT INTO locks (id) VALUES (9)").execute(sqlite(client.api().storage())?).await;

    assert_eq!(refused.err().map(|error| Problem::from(error).status()), Some(StatusCode::INTERNAL_SERVER_ERROR));
    Ok(())
}

#[tokio::test]
async fn hides_any_other_error() -> Outcome<()> {
    let (_folder, client) = client().await?;
    let failed = client.get("/broken").await?;

    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(failed.json::<Value>()?.get("detail"), None);
    Ok(())
}

#[test]
fn keeps_why_a_file_was_not_stored_for_the_log() {
    let problem = Problem::from(StoreError::from(std::io::Error::other("no space left")));

    assert_eq!(problem.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(problem.source().map(ToString::to_string).as_deref(), Some("no space left"));
}

/// The storage of a file of the folder.
fn storage(folder: &TempDir) -> Outcome<Storage> {
    let database_url = format!("sqlite:{}", folder.path().join("api.sqlite").display()).parse()?;

    Ok(Storage::new(&Config { database_url, ..Config::default() }))
}

/// Opens a new file as many workers do.
async fn open_together(workers: usize) -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let mut opened = JoinSet::new();

    for _ in 0..workers {
        let pool = storage(&folder)?.pool()?.clone();
        opened.spawn(async move { pool.ping().await });
    }

    Ok(opened.join_all().await.into_iter().collect::<std::result::Result<_, _>>()?)
}

/// `SQLite` refuses at once, to some of the workers that start together, the log of a new file: not at each run.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn opens_a_new_file_from_many_workers_at_once() -> Outcome<()> {
    for _ in 0..200 {
        open_together(12).await?;
    }

    Ok(())
}

#[tokio::test]
async fn refuses_a_file_that_is_no_database() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("api.sqlite"), "The notes of a meeting. ".repeat(50))?;

    assert!(matches!(storage(&folder)?.pool()?.ping().await, Err(StorageError::Database(_))));
    Ok(())
}

#[test]
fn needs_the_address_of_a_known_database() {
    let wrong =
        ["redis://localhost", "", "postgres://localhost/api?sslmode=wrong", "mysql://localhost/api?ssl-mode=no"];

    for url in wrong {
        assert_eq!(url.parse::<orbel::DatabaseUrl>().err(), Some(orbel::DatabaseUrlError::Malformed), "{url}");
    }
}
