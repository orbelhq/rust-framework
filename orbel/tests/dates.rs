//! The dates of a model, which every storage sorts and filters by their moment.

use std::error::Error;

use orbel::{Database, Model, Secret, Storage, Table, Values};
use serde::{Deserialize, Serialize};
use sqlx::raw_sql;
use time::OffsetDateTime;
use time::macros::datetime;

type Test = Result<(), Box<dyn Error>>;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Visit {
    id: i64,
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
}

impl Model for Visit {
    const TABLE: &'static str = "visits";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![("at", self.at.into())]
    }
}

/// In the order of the time. Their texts have another one: that of the hour, and of the fraction that RFC 3339 cuts.
const MOMENTS: [OffsetDateTime; 4] = [
    datetime!(2026-12-22 11:59:59 +02:00),
    datetime!(2026-12-22 10:00:00 UTC),
    datetime!(2026-12-22 09:00:00.5 -01:00),
    datetime!(2026-12-22 10:00:00.55 UTC),
];

async fn sort_and_filter(storage: &Storage) -> Test {
    let visits = Table::new(storage);

    for at in MOMENTS.into_iter().rev() {
        visits.create(Visit { id: 0, at }).await?;
    }

    let sorted = visits.select().sort_by(Some("at")).take(4).await?;
    assert!(sorted.iter().map(|visit| visit.at).eq(MOMENTS), "{sorted:?}");
    assert_eq!(visits.select().filter_range("at", datetime!(2026-12-22 11:00:00.2 +01:00)..).count().await?, 2);
    assert_eq!(visits.select().filter("at", Some(datetime!(2026-12-22 12:00 +02:00))).count().await?, 1);
    Ok(())
}

/// Makes the table again, for a server that has it from an earlier run.
async fn create(address: &Secret) -> Result<Database, Box<dyn Error>> {
    let database = Database::connect(address).await?;

    match &database {
        Database::Sqlite(pool) => {
            raw_sql("CREATE TABLE visits (id INTEGER PRIMARY KEY, at TIMESTAMP)").execute(pool).await?;
        }
        Database::Postgres(pool) => {
            let table = "DROP TABLE IF EXISTS visits; CREATE TABLE visits (id BIGSERIAL PRIMARY KEY, at TIMESTAMPTZ)";
            raw_sql(table).execute(pool).await?;
        }
        Database::MySql(pool) => {
            let table = "DROP TABLE IF EXISTS visits;
                         CREATE TABLE visits (id BIGINT AUTO_INCREMENT PRIMARY KEY, at TIMESTAMP(6) NULL)";
            raw_sql(table).execute(pool).await?;
        }
    }

    Ok(database)
}

#[tokio::test]
async fn sorts_the_dates_of_the_json_files() -> Test {
    let folder = tempfile::tempdir()?;

    sort_and_filter(&Storage::json(folder.path())).await
}

/// `TEST_DATABASES` adds each server to `SQLite`, as in `databases.rs`.
#[tokio::test]
async fn sorts_the_dates_of_each_database() -> Test {
    let folder = tempfile::tempdir()?;
    let sqlite = format!("sqlite=sqlite:{}", folder.path().join("api.sqlite").display());
    let servers = std::env::var("TEST_DATABASES").unwrap_or_default();

    for server in servers.split_whitespace().chain([sqlite.as_str()]) {
        let (_name, url) = server.split_once('=').ok_or("no address")?;
        sort_and_filter(&Storage::Database(create(&Secret::new(url)).await?)).await?;
    }

    Ok(())
}
