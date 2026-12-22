//! The places where the sessions are kept, for one server or several.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use orbel::testing::Client;
use orbel::{App, Config, Database, Resource, Router, Secret, Session, Sessions, StatusCode};
use tempfile::TempDir;
use tokio::task::yield_now;
use tower_sessions_core::SessionStore;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store::Result as Stored;
use tower_sessions_sqlx_store::SqliteStore;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// A store that looks for an id before it writes it, as those of `PostgreSQL` and `MySQL`.
#[derive(Debug)]
struct TwoSteps(Arc<dyn SessionStore>);

#[async_trait]
impl SessionStore for TwoSteps {
    async fn create(&self, record: &mut Record) -> Stored<()> {
        if self.load(&record.id).await?.is_some() {
            record.id = Id::default();
        }

        yield_now().await;
        self.save(record).await
    }

    async fn save(&self, record: &Record) -> Stored<()> {
        self.0.save(record).await
    }

    async fn load(&self, id: &Id) -> Stored<Option<Record>> {
        self.0.load(id).await
    }

    async fn delete(&self, id: &Id) -> Stored<()> {
        self.0.delete(id).await
    }
}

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

/// The statuses of the errors when a session is rotated twelve times at once, half on each server.
async fn refusals(servers: [&Sessions; 2], session: &Session<u8>) -> Vec<StatusCode> {
    let requests = (0..6).flat_map(|_| servers).map(|sessions| sessions.rotate(session.clone()));

    join_all(requests).await.into_iter().filter_map(Result::err).map(|problem| problem.status()).collect()
}

/// Checks that a token gives one session, a few times: requests may follow each other by luck.
async fn rotate_once(first: &Config, second: &Config) -> Outcome<()> {
    let (first, second) = (Sessions::new(first), Sessions::new(second));

    for account in ["1", "2", "3"] {
        let session = first.start(account, 7).await?;
        assert_eq!(refusals([&first, &second], &session).await, [StatusCode::UNAUTHORIZED; 11]);
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rotates_a_token_once_in_files() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = Config { session_path: folder.path().into(), ..Config::default() };
    rotate_once(&config, &config).await?;

    // The three sessions, and the marks of their tokens.
    assert_eq!(folder.path().read_dir()?.count(), 6);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rotates_a_token_once_on_every_server() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    rotate_once(&server(&folder).await?, &server(&folder).await?).await
}

#[tokio::test]
async fn rotates_a_token_once_on_a_server_whose_store_takes_two_steps() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = server(&folder).await?;
    let store = config.session_store.clone().ok_or("no store")?;
    let sessions = Sessions::new(&Config { session_store: Some(Arc::new(TwoSteps(store))), ..config });
    let session = sessions.start("1", 7).await?;

    assert_eq!(refusals([&sessions, &sessions.clone()], &session).await, [StatusCode::UNAUTHORIZED; 11]);
    Ok(())
}

/// A link to nothing reads as an empty folder, where no file can be written.
#[cfg(unix)]
#[tokio::test]
async fn starts_no_session_that_cannot_be_kept() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let session_path = folder.path().join("sessions");
    std::os::unix::fs::symlink(folder.path().join("missing"), &session_path)?;
    let sessions = Sessions::new(&Config { session_path, ..Config::default() });

    assert!(sessions.find::<u8>("unknown").await?.is_none());
    assert!(sessions.start("1", 7_u8).await.is_err());
    Ok(())
}
