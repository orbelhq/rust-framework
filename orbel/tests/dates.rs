//! The dates of a model, which every database sorts and filters by their moment.

use std::error::Error;

use orbel::{Config, DateTime, Model, Paging, Pool, Storage, Table, Values};
use sqlx::raw_sql;
use time::OffsetDateTime;
use time::macros::datetime;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Visit {
    id: i64,
    at: DateTime,
    #[sqlx(rename = "left_at")]
    left: Option<DateTime>,
}

impl Model for Visit {
    type Id = i64;

    const TABLE: &'static str = "visits";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("at", self.at.into()), ("left_at", self.left.into())]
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
        visits.create(Visit { id: 0, at: at.into(), left: Some(DateTime::now()) }).await?;
    }

    let sorted = visits.select().sort_by(Some("at")).paginate(Paging::default()).await?;
    let sorted = sorted.records();
    assert!(sorted.iter().map(|visit| (visit.id, visit.at.value())).eq((1..=4).rev().zip(MOMENTS)), "{sorted:?}");
    let noon = visits.select().filter("at", Some(datetime!(2026-12-22 12:00 +02:00))).first().await?;
    assert_eq!(noon.map(|visit| visit.id), Some(3));
    Ok(())
}

const POSTGRES: &str = "DROP TABLE IF EXISTS visits;
CREATE TABLE visits (id BIGSERIAL PRIMARY KEY, at TIMESTAMPTZ, left_at TIMESTAMPTZ)";

const MYSQL: &str = "DROP TABLE IF EXISTS visits;
CREATE TABLE visits (id BIGINT AUTO_INCREMENT PRIMARY KEY, at TIMESTAMP(6) NULL, left_at TIMESTAMP(6) NULL)";

/// Makes the table again, for a server that has it from an earlier run.
async fn create(url: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    let storage = Storage::new(&Config { database_url: url.parse()?, ..Config::default() });

    match storage.pool()? {
        Pool::Sqlite(pool) => {
            raw_sql("CREATE TABLE visits (id INTEGER PRIMARY KEY, at TIMESTAMP, left_at TIMESTAMP)")
                .execute(pool)
                .await?;
        }
        Pool::Postgres(pool) => {
            raw_sql(POSTGRES).execute(pool).await?;
        }
        Pool::MySql(pool) => {
            raw_sql(MYSQL).execute(pool).await?;
        }
    }

    Ok(storage)
}

/// `TEST_DATABASES` adds each server to `SQLite`, as in `databases.rs`.
#[tokio::test]
async fn sorts_the_dates_of_each_database() -> Test {
    let folder = tempfile::tempdir()?;
    let sqlite = format!("sqlite=sqlite:{}", folder.path().join("api.sqlite").display());
    let servers = std::env::var("TEST_DATABASES").unwrap_or_default();

    for server in servers.split_whitespace().chain([sqlite.as_str()]) {
        let (_name, url) = server.split_once('=').ok_or("no address")?;
        sort_and_filter(&create(url).await?).await?;
    }

    Ok(())
}

#[test]
fn is_a_text_in_json() -> Test {
    let moment: DateTime = serde_json::from_str("\"2026-12-22T12:00:00+02:00\"")?;

    assert_eq!(moment.value(), datetime!(2026-12-22 10:00 UTC));
    assert_eq!(serde_json::to_value(moment)?, "2026-12-22T12:00:00+02:00");
    assert_eq!(sea_query::Value::from(None::<DateTime>), None::<OffsetDateTime>.into());
    Ok(())
}
