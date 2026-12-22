//! The sessions that several servers share.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use orbel::testing::Client;
use orbel::{App, Config, Database, Resource, Router, Secret, Session, Sessions, StatusCode};
use tempfile::TempDir;
use tower_sessions_sqlx_store::SqliteStore;

type Outcome<T> = Result<T, Box<dyn Error>>;

async fn me(session: Session<String>) -> Resource<String> {
    Resource(session.values)
}

/// The settings of a server with a connection of its own to the database of the folder.
async fn server(folder: &TempDir) -> Outcome<Config> {
    let url = Secret::new(format!("sqlite:{}", folder.path().join("api.sqlite").display()));
    let Database::Sqlite(pool) = Database::connect(&url).await? else { return Err("not SQLite".into()) };
    let store = SqliteStore::new(pool);
    store.migrate().await?;

    Ok(Config { session_path: "missing".into(), session_store: Some(Arc::new(store)), ..Config::default() })
}

/// The status of `GET /me` on the server, for the client of this token.
async fn status(config: &Config, token: &str) -> Outcome<StatusCode> {
    let routes = Router::new().get("/me", me).require_session();
    let client = Client::new(App::new(config.clone()).routes(routes).build()?);
    let signed = client.with_header("authorization".parse()?, format!("Bearer {token}").parse()?);

    Ok(signed.get("/me").await?.status())
}

#[tokio::test]
async fn opens_on_a_server_the_session_that_another_one_started() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let (first, second) = (server(&folder).await?, server(&folder).await?);
    let session = Sessions::new(&first).start("1", String::from("Ada")).await?;
    let rotated = Sessions::new(&second).rotate(session.clone()).await?;

    assert_eq!(status(&first, session.token()).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(status(&first, rotated.token()).await?, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn ends_a_session_on_every_server() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let (first, second) = (server(&folder).await?, server(&folder).await?);
    let session = Sessions::new(&first).start("1", String::from("Ada")).await?;
    assert_eq!(status(&second, session.token()).await?, StatusCode::OK);

    Sessions::new(&first).end(&session).await?;
    assert_eq!(status(&second, session.token()).await?, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn ends_a_shared_session_after_its_lifetime() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = Config { session_lifetime: Duration::ZERO, ..server(&folder).await? };
    let session = Sessions::new(&config).start("1", String::from("Ada")).await?;

    assert_eq!(status(&config, session.token()).await?, StatusCode::UNAUTHORIZED);
    Ok(())
}
