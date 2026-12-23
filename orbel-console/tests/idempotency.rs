//! The migration of the table that the idempotent routes need.

use std::error::Error;
use std::fs;
use std::path::Path;

use orbel::{App, Config, Pool, Storage};
use orbel_console::{Console, Outcome};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

const FILE: &str = "src/database/migrations/0001_create_idempotency_keys.sql";

async fn make(folder: &Path, config: Config) -> Outcome {
    Console::new(App::new).call(folder, config, &["make", "migration", "idempotency"]).await
}

/// `MySQL` ends a `TEXT` at 64 KB, which an answer may pass.
#[tokio::test]
async fn writes_the_types_of_each_database() -> Test {
    for (url, long) in [("sqlite::memory:", "TEXT"), ("postgres://db/api", "TEXT"), ("mysql://db/api", "MEDIUMTEXT")] {
        let folder = tempfile::tempdir()?;
        let made = make(folder.path(), Config { database_url: url.parse()?, ..Config::default() }).await;
        let sql = fs::read_to_string(folder.path().join(FILE))?;

        assert!(made.output.starts_with(&format!("Written: {FILE}\n")), "{}", made.output);
        assert!(sql.contains(&format!("    response {long} NOT NULL\n);\n")), "{sql}");
    }

    Ok(())
}

#[tokio::test]
async fn writes_the_table_once() -> Test {
    let folder = tempfile::tempdir()?;
    let others = folder.path().join("src/database/migrations");
    fs::create_dir_all(&others)?;
    fs::write(others.join("0001_create_users.sql"), "")?;

    assert_eq!(make(folder.path(), Config::default()).await.code, 0);
    let again = make(folder.path(), Config::default()).await;
    let reason = "src/database/migrations/0002_create_idempotency_keys.sql exists already: nothing was written.\n";
    assert_eq!((again.code, again.errors.as_str()), (1, reason));
    Ok(())
}

#[tokio::test]
async fn writes_what_the_database_takes() -> Test {
    let folder = tempfile::tempdir()?;
    let config = Config { database_url: "sqlite::memory:".parse()?, ..Config::default() };
    make(folder.path(), config.clone()).await;
    let sql = fs::read_to_string(folder.path().join(FILE))?;
    let storage = Storage::new(&config);
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("another database".into()) };

    sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(pool).await?;
    Ok(())
}
