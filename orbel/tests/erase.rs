//! The erased database, on each engine.

use std::error::Error;
use std::path::Path;

use orbel::{Config, Pool, Storage};
use sqlx::migrate::Migrator;
use sqlx::{query_scalar, raw_sql};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// Foreign keys that make a cycle, a view, a virtual table with its own tables, and a name to quote.
const FILLED: &str = r#"
    CREATE TABLE teams (id INTEGER PRIMARY KEY AUTOINCREMENT, lead_id INTEGER REFERENCES users (id));
    CREATE TABLE users (id INTEGER PRIMARY KEY, team_id INTEGER REFERENCES teams (id));
    INSERT INTO teams (id) VALUES (1); INSERT INTO users VALUES (1, 1); UPDATE teams SET lead_id = 1;
    CREATE VIEW leads AS SELECT lead_id FROM teams; CREATE VIRTUAL TABLE pages USING fts5(body);
    CREATE TABLE "a ""b""" (id INTEGER);"#;

#[tokio::test]
async fn leaves_nothing_in_sqlite_and_its_foreign_keys_on() -> Test {
    let storage = Storage::new(&Config { database_url: "sqlite::memory:".parse()?, ..Config::default() });
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("no SQLite".into()) };
    raw_sql(FILLED).execute(pool).await?;

    storage.pool()?.erase().await?;
    storage.pool()?.erase().await?;

    let left = "SELECT count(*) FROM sqlite_master WHERE name <> 'sqlite_sequence'";
    assert_eq!(query_scalar::<_, i64>(left).fetch_one(pool).await?, 0);
    assert_eq!(query_scalar::<_, i64>("PRAGMA foreign_keys").fetch_one(pool).await?, 1);
    Ok(())
}

/// `TEST_DATABASES` names each server, as in `tests/databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn is_migrated_again_on_a_server() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (name, url) = server.split_once('=').ok_or("no address")?;
        let storage = Storage::new(&Config { database_url: url.parse()?, ..Config::default() });
        let pool = storage.pool()?;
        let migrations = Migrator::new(Path::new("tests/migrations").join(name)).await?;

        for _ in 0..2 {
            pool.erase().await?;
            assert!(pool.applied(&migrations).await?.is_empty());
            pool.migrate(&migrations).await?;
        }

        // The other tests start from an empty database.
        pool.erase().await?;
    }

    Ok(())
}
