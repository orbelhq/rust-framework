//! The end of every session of an account.

use std::error::Error;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use orbel::{Cache, Config, Database, Secret, Session, Sessions};
use tokio::time::sleep;
use tower_sessions_core::SessionStore;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store::Result as Stored;
use tower_sessions_sqlx_store::SqliteStore;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// A store that saves only a record that exists, as that of Redis.
#[derive(Debug, Clone)]
struct Strict(SqliteStore);

#[async_trait]
impl SessionStore for Strict {
    async fn create(&self, record: &mut Record) -> Stored<()> {
        self.0.create(record).await
    }

    async fn save(&self, record: &Record) -> Stored<()> {
        if self.0.load(&record.id).await?.is_some() { self.0.save(record).await } else { Ok(()) }
    }

    async fn load(&self, id: &Id) -> Stored<Option<Record>> {
        self.0.load(id).await
    }

    async fn delete(&self, id: &Id) -> Stored<()> {
        self.0.delete(id).await
    }
}

/// The sessions in the files of the folder.
fn in_files(folder: &Path) -> Sessions {
    Sessions::new(&Config { session_path: folder.into(), ..Config::default() })
}

async fn in_strict_store(folder: &Path) -> Outcome<Sessions> {
    let url = Secret::new(format!("sqlite:{}", folder.join("api.sqlite").display()));
    let Database::Sqlite(pool) = Database::connect(&url).await? else { return Err("not SQLite".into()) };
    let store = SqliteStore::new(pool);
    store.migrate().await?;

    Ok(Sessions::new(&Config { session_store: Some(Arc::new(Strict(store))), ..Config::default() }))
}

async fn is_open(sessions: &Sessions, session: &Session<u8>) -> io::Result<bool> {
    Ok(sessions.find::<u8>(session.token()).await?.is_some())
}

/// Ends the sessions of an account twice: each time those before end, and those after go on.
async fn end_twice(sessions: &Sessions) -> io::Result<()> {
    let other = sessions.start("2", 0).await?;

    for device in 1..=2 {
        let (phone, laptop) = (sessions.start("1", device).await?, sessions.start("1", device).await?);
        assert_eq!((is_open(sessions, &phone).await?, is_open(sessions, &laptop).await?), (true, true));

        sessions.end_all("1").await?;
        assert_eq!((is_open(sessions, &phone).await?, is_open(sessions, &laptop).await?), (false, false));
    }

    assert!(is_open(sessions, &other).await?);
    Ok(())
}

#[tokio::test]
async fn ends_the_sessions_of_one_account() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    Ok(end_twice(&in_files(folder.path())).await?)
}

#[tokio::test]
async fn ends_them_in_a_store_that_saves_only_what_exists() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    Ok(end_twice(&in_strict_store(folder.path()).await?).await?)
}

#[tokio::test]
async fn ends_them_twice_at_once() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let sessions = in_strict_store(folder.path()).await?;
    let before = sessions.start("1", 1).await?;
    tokio::try_join!(sessions.end_all("1"), sessions.end_all("1"))?;
    let after = sessions.start("1", 2).await?;

    assert_eq!((is_open(&sessions, &before).await?, is_open(&sessions, &after).await?), (false, true));
    Ok(())
}

#[tokio::test]
async fn ends_a_session_that_rotates_meanwhile() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let sessions = in_files(folder.path());
    let session = sessions.start("1", 7).await?;
    sessions.end_all("1").await?;
    let rotated = sessions.rotate(session).await?;

    assert!(!is_open(&sessions, &rotated).await?);
    Ok(())
}

#[tokio::test]
async fn never_opens_again_a_session_that_outlives_the_setting() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let session_lifetime = Duration::from_millis(1);
    let shorter = Sessions::new(&Config { session_path: folder.path().into(), session_lifetime, ..Config::default() });
    let session = in_files(folder.path()).start("1", 7).await?;
    shorter.end_all("1").await?;
    sleep(Duration::from_millis(20)).await;

    assert!(!is_open(&shorter, &session).await?);
    Ok(())
}

#[tokio::test]
async fn lasts_400_days_at_most() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = Config { session_path: folder.path().into(), session_lifetime: Duration::MAX, ..Config::default() };
    let sessions = Sessions::new(&config);

    assert!(sessions.cookie(&sessions.start("1", 7).await?).contains("; Max-Age=34560000;"));
    Ok(())
}

#[tokio::test]
async fn opens_nothing_with_the_key_of_an_account() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let sessions = in_files(folder.path());
    sessions.end_all("1").await?;

    assert!(sessions.find::<u8>("account:1").await?.is_none());
    Ok(())
}

#[tokio::test]
async fn fails_when_the_sessions_cannot_end() -> Outcome<()> {
    let file = tempfile::NamedTempFile::new()?;

    assert!(in_files(file.path()).end_all("1").await.is_err());
    Ok(())
}

#[tokio::test]
async fn outlives_the_cache() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let (cache_path, session_path) = (folder.path().join("cache"), folder.path().join("sessions"));
    let config = Config { cache_path, session_path, ..Config::default() };
    let sessions = Sessions::new(&config);
    let session = sessions.start("1", 7).await?;
    Cache::new(config.cache_path).clear().await?;

    assert!(is_open(&sessions, &session).await?);
    Ok(())
}
