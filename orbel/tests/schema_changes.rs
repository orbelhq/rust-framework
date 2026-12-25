//! A migration that changes a table while the API reads it.

use std::error::Error;

use orbel::{Config, Model, Pool, Storage, StorageError, StoreError, Table, Values};
use sqlx::raw_sql;
use tempfile::TempDir;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Stay {
    id: i64,
    nights: i64,
}

impl Model for Stay {
    type Id = i64;

    const TABLE: &'static str = "stays";
    const COLUMNS: &'static [&'static str] = &["nights"];

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("nights", self.nights.into())]
    }
}

/// A file of `SQLite`, and the servers that `TEST_DATABASES` names, as in `databases.rs`.
fn databases(folder: &TempDir) -> Vec<String> {
    let file = format!("sqlite:{}", folder.path().join("stays.sqlite").display());
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();
    let servers = named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned()));

    std::iter::once(file).chain(servers).collect()
}

/// A storage of one connection, so that each query meets the statements that the last one prepared.
fn open(url: &str) -> Outcome<Storage> {
    let variables = [("DATABASE_URL", url), ("DATABASE_MAX_CONNECTIONS", "1")];

    Ok(Storage::new(&Config::from_variables(&variables.into_iter().collect())?))
}

async fn run(storage: &Storage, statement: &'static str) -> Result<(), StorageError> {
    let sql = raw_sql(statement);
    let ran = match storage.pool()? {
        Pool::Sqlite(pool) => sql.execute(pool).await.map(drop),
        Pool::Postgres(pool) => sql.execute(pool).await.map(drop),
        Pool::MySql(pool) => sql.execute(pool).await.map(drop),
    };

    Ok(ran?)
}

/// Adds a night to the stay, and reads it.
async fn extend(stays: &Table<Stay>) -> Outcome<i64> {
    let add_a_night = |stay: &mut Stay| {
        stay.nights += 1;
        Ok::<_, StoreError>(())
    };
    let changed = stays.change(1, add_a_night).await;
    let nights = changed.map_err(|error| format!("{error:?}"))?.nights;
    assert_eq!(stays.find(1).await?, Stay { id: 1, nights });

    Ok(nights)
}

/// The API goes on, while another process adds a column, then removes it.
async fn migrate_under_the_api(url: &str) -> Outcome<()> {
    let (api, other) = (open(url)?, open(url)?);
    run(&other, "DROP TABLE IF EXISTS stays").await?;
    run(&other, "CREATE TABLE stays (id BIGINT PRIMARY KEY, nights BIGINT NOT NULL)").await?;
    run(&other, "INSERT INTO stays VALUES (1, 1)").await?;
    let stays = Table::new(&api);
    assert_eq!(extend(&stays).await?, 2);

    run(&other, "ALTER TABLE stays ADD COLUMN note TEXT").await?;
    assert_eq!(extend(&stays).await?, 3, "{url}");
    run(&other, "ALTER TABLE stays DROP COLUMN note").await?;
    assert_eq!(extend(&stays).await?, 4, "{url}");
    Ok(())
}

#[tokio::test]
async fn reads_a_table_whose_columns_change() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    for url in databases(&folder) {
        migrate_under_the_api(&url).await?;
    }

    Ok(())
}
