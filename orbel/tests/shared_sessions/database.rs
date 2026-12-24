//! The sessions in the table of a database.

use std::error::Error;
use std::time::Duration;

use orbel::{DatabaseSessions, ExpiredDeletion, Pool, SessionStore};
use serde_json::json;
use tempfile::TempDir;
use time::OffsetDateTime;
use tower_sessions_core::session::{Id, Record};

use crate::table;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// The address of a database of the folder.
fn sqlite(folder: &TempDir) -> String {
    format!("sqlite:{}", folder.path().join("api.sqlite").display())
}

/// The sessions of a new file, and those of each server that `TEST_DATABASES` names, as in `databases.rs`.
async fn stores(folder: &TempDir) -> Outcome<Vec<DatabaseSessions>> {
    let mut stores = vec![table::open(&sqlite(folder)).await?];

    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_name, url) = server.split_once('=').ok_or("no address")?;
        stores.push(table::open(url).await?);
    }

    Ok(stores)
}

/// A record of this name, that expires in an hour.
fn record(name: &str) -> Outcome<Record> {
    let expiry_date = (OffsetDateTime::now_utc() + Duration::from_hours(1)).replace_nanosecond(0)?;

    Ok(Record { id: Id::default(), data: [("name".into(), json!(name))].into(), expiry_date })
}

async fn take_an_id_twice(store: &DatabaseSessions) -> Outcome<()> {
    let mut first = record("Ada")?;
    let mut second = Record { id: first.id, ..record("Alan")? };
    store.create(&mut first).await?;
    store.create(&mut second).await?;

    assert_ne!(first.id, second.id);
    assert_eq!(store.load(&first.id).await?, Some(first));
    assert_eq!(store.load(&second.id).await?, Some(second));
    Ok(())
}

#[tokio::test]
async fn gives_another_id_to_a_record_whose_id_is_taken() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    for store in stores(&folder).await? {
        take_an_id_twice(&store).await?;
    }

    Ok(())
}

async fn save_twice(store: &DatabaseSessions) -> Outcome<()> {
    let first = record("Ada")?;
    let second = Record { id: first.id, ..record("Alan")? };

    for saved in [first, second] {
        store.save(&saved).await?;
        assert_eq!(store.load(&saved.id).await?, Some(saved));
    }

    Ok(())
}

#[tokio::test]
async fn saves_a_record_that_exists_or_not() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    for store in stores(&folder).await? {
        save_twice(&store).await?;
    }

    Ok(())
}

#[tokio::test]
async fn deletes_a_record() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let record = record("Ada")?;

    for store in stores(&folder).await? {
        store.save(&record).await?;
        store.delete(&record.id).await?;
        assert_eq!(store.load(&record.id).await?, None);
    }

    Ok(())
}

/// Saves a record that has just expired, and gives its id.
async fn expire(store: &DatabaseSessions) -> Outcome<Id> {
    let expired = Record { expiry_date: OffsetDateTime::now_utc(), ..record("Alan")? };
    store.save(&expired).await?;
    assert_eq!(store.load(&expired.id).await?, None);

    Ok(expired.id)
}

/// The id of an expired record is free once its row is deleted.
async fn delete_expired(store: &DatabaseSessions) -> Outcome<()> {
    let (id, current) = (expire(store).await?, record("Ada")?);
    store.save(&current).await?;
    store.delete_expired().await?;
    let mut next = Record { id, ..record("Grace")? };
    store.create(&mut next).await?;

    assert_eq!(next.id, id);
    assert_eq!(store.load(&current.id).await?, Some(current));
    Ok(())
}

#[tokio::test]
async fn deletes_the_expired_records_alone() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    for store in stores(&folder).await? {
        delete_expired(&store).await?;
    }

    Ok(())
}

/// They are deleted a thousand at a time.
#[tokio::test]
async fn deletes_all_the_expired_records_however_many() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let store = table::open(&sqlite(&folder)).await?;
    let storage = table::storage(&sqlite(&folder))?;
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };
    let many = "WITH RECURSIVE number AS (SELECT 1 AS n UNION ALL SELECT n + 1 FROM number WHERE n < 2001)
                INSERT INTO sessions SELECT 'old-' || n, '{}', 1 FROM number";
    sqlx::raw_sql(many).execute(pool).await?;
    store.save(&record("Ada")?).await?;
    store.delete_expired().await?;
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions").fetch_one(pool).await?;

    assert_eq!(left, 1);
    Ok(())
}

#[tokio::test]
async fn fails_without_its_table() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let store = DatabaseSessions::new(&table::storage(&sqlite(&folder))?);
    let mut record = record("Ada")?;

    assert!(store.create(&mut record).await.is_err());
    assert!(store.delete_expired().await.is_err());
    assert!(store.load(&record.id).await.is_err());
    assert!(store.delete(&record.id).await.is_err());
    Ok(())
}

/// Writes something else than a session in every row.
async fn damage(url: &str) -> Outcome<()> {
    let storage = table::storage(url)?;
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };
    sqlx::query("UPDATE sessions SET content = 'no JSON'").execute(pool).await?;

    Ok(())
}

#[tokio::test]
async fn fails_on_a_row_that_holds_no_session() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let url = sqlite(&folder);
    let (store, record) = (table::open(&url).await?, record("Ada")?);
    store.save(&record).await?;
    damage(&url).await?;

    assert!(store.load(&record.id).await.is_err());
    Ok(())
}
