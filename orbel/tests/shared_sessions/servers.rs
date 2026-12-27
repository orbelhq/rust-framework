//! The places where the sessions are kept, for one server or several.

use std::error::Error;
use std::time::Duration;

use futures_util::future::join_all;
use orbel::testing::Client;
use orbel::{App, Config, Resource, Routes, Session, Sessions, StatusCode, get};
use tempfile::TempDir;

use crate::account::in_files;
use crate::table;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

async fn me(session: Session<String>) -> Resource<String> {
    Resource(session.values)
}

/// One of the servers of an API.
struct Server {
    client: Client,
    sessions: Sessions,
}

/// A server with a connection of its own to the database of the folder.
async fn server(folder: &TempDir) -> Outcome<Server> {
    sharing(&format!("sqlite:{}", folder.path().join("api.sqlite").display()), Config::default()).await
}

/// A server that keeps its sessions in this database.
async fn sharing(url: &str, config: Config) -> Outcome<Server> {
    let config = Config { cache_path: "missing".into(), ..config };
    let routes = Routes::new([get("/me", me).require_session()]);
    let app = App::new(config).session_store(table::open(url).await?).routes(|_| routes);

    Ok(Server { sessions: app.sessions(), client: Client::of(app.build()?) })
}

/// The status of `GET /me` on the server, for the client of this token.
async fn status(server: &Server, token: &str) -> Outcome<StatusCode> {
    let signed = server.client.clone().with_header("authorization".parse()?, format!("Bearer {token}").parse()?);

    Ok(signed.get("/me").await?.status())
}

#[tokio::test]
async fn opens_on_a_server_the_session_that_another_one_started() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let (first, second) = (server(&folder).await?, server(&folder).await?);
    let session = first.sessions.start("1", String::from("Ada")).await?;
    let rotated = second.sessions.rotate(session.clone()).await?;

    assert_eq!(status(&first, session.token()).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(status(&first, rotated.token()).await?, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn ends_a_session_on_every_server() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let (first, second) = (server(&folder).await?, server(&folder).await?);
    let session = first.sessions.start("1", String::from("Ada")).await?;
    assert_eq!(status(&second, session.token()).await?, StatusCode::OK);

    first.sessions.end(&session).await?;
    assert_eq!(status(&second, session.token()).await?, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn ends_a_shared_session_after_its_lifetime() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let url = format!("sqlite:{}", folder.path().join("api.sqlite").display());
    let server = sharing(&url, Config { session_lifetime: Duration::ZERO, ..Config::default() }).await?;
    let session = server.sessions.start("1", String::from("Ada")).await?;

    assert_eq!(status(&server, session.token()).await?, StatusCode::UNAUTHORIZED);
    Ok(())
}

/// The statuses of the errors when a session is rotated twelve times at once, half on each server.
async fn refusals(servers: [&Sessions; 2], session: &Session<u8>) -> Vec<StatusCode> {
    let requests = (0..6).flat_map(|_| servers).map(|sessions| sessions.rotate(session.clone()));

    join_all(requests).await.into_iter().filter_map(Result::err).map(|problem| problem.status()).collect()
}

/// Checks that a token gives one session, a few times: requests may follow each other by luck.
async fn rotate_once(first: &Sessions, second: &Sessions) -> Outcome<()> {
    for account in ["1", "2", "3"] {
        let session = first.start(account, 7).await?;
        assert_eq!(refusals([first, second], &session).await, [StatusCode::UNAUTHORIZED; 11]);
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rotates_a_token_once_in_files() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let sessions = in_files(folder.path());
    rotate_once(&sessions, &sessions).await?;

    // The three sessions, and the marks of their tokens.
    assert_eq!(folder.path().read_dir()?.count(), 6);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rotates_a_token_once_on_every_server() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    let (first, second) = (server(&folder).await?, server(&folder).await?);

    rotate_once(&first.sessions, &second.sessions).await
}

/// `TEST_DATABASES` names each server of a database, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn rotates_a_token_once_on_every_server_of_a_database() -> Outcome<()> {
    for database in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_name, url) = database.split_once('=').ok_or("no address")?;
        let (first, second) = (sharing(url, Config::default()).await?, sharing(url, Config::default()).await?);

        rotate_once(&first.sessions, &second.sessions).await?;
    }

    Ok(())
}

/// A link to nothing reads as an empty folder, where no file can be written.
#[cfg(unix)]
#[tokio::test]
async fn starts_no_session_that_cannot_be_kept() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let cache_path = folder.path().join("sessions");
    std::os::unix::fs::symlink(folder.path().join("missing"), &cache_path)?;
    let sessions = in_files(&cache_path);

    assert!(sessions.find::<u8>("unknown").await?.is_none());
    assert!(sessions.start("1", 7_u8).await.is_err());
    Ok(())
}
