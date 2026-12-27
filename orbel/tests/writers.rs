//! The writes of a file of `SQLite`, which takes one at a time.

use std::error::Error;
use std::num::NonZeroU32;
use std::time::Duration;

use futures_util::future::join_all;
use orbel::{Config, Model, Paging, Pool, Storage, StoreError, Table, Values};
use sqlx::raw_sql;
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// Long enough for each write to ask for its turn.
const MOMENT: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, sqlx::FromRow)]
struct Ticket {
    id: i64,
    number: i64,
}

impl Model for Ticket {
    type Id = i64;

    const TABLE: &'static str = "tickets";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("number", self.number.into())]
    }
}

/// An empty table in a file, that lasts as long as the folder.
async fn open(connections: u32) -> Outcome<(TempDir, Storage)> {
    let folder = tempfile::tempdir()?;
    let database_url = format!("sqlite:{}", folder.path().join("tickets.sqlite").display()).parse()?;
    let database_max_connections = NonZeroU32::new(connections).ok_or("no connection")?;
    let storage = Storage::new(&Config { database_url, database_max_connections, ..Config::default() });
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not a file".into()) };
    raw_sql("CREATE TABLE tickets (id INTEGER PRIMARY KEY, number INTEGER NOT NULL UNIQUE)").execute(pool).await?;

    Ok((folder, storage))
}

async fn write(storage: &Storage, number: i64) -> Result<(), StoreError> {
    Table::new(storage).create(Ticket { id: 0, number }).await.map(drop)
}

/// Writes alone, or in a transaction of its own.
async fn write_either_way(storage: &Storage, number: i64) -> Result<(), StoreError> {
    if number % 2 == 0 {
        return write(storage, number).await;
    }

    let transaction = storage.begin().await?;
    write(transaction.storage(), number).await?;

    Ok(transaction.commit().await?)
}

/// The numbers, in the order of their ids: that of the writes.
async fn written(storage: &Storage) -> Result<Vec<i64>, StoreError> {
    let page = Table::<Ticket>::new(storage).select().paginate(Paging::default()).await?;

    Ok(page.records().iter().map(|ticket| ticket.number).collect())
}

#[tokio::test]
async fn writes_in_the_order_of_arrival() -> Outcome<()> {
    let (_folder, storage) = open(25).await?;
    let holder = storage.begin().await?;
    let writes = join_all((0..12).map(|number| write_either_way(&storage, number)));

    let (written_all, released) = tokio::join!(writes, async {
        sleep(MOMENT).await;
        holder.commit().await
    });

    released?;
    written_all.into_iter().collect::<Result<(), _>>()?;
    assert_eq!(written(&storage).await?, (0..12).collect::<Vec<_>>());
    Ok(())
}

#[tokio::test]
async fn reads_while_writes_wait() -> Outcome<()> {
    let (_folder, storage) = open(2).await?;
    let holder = storage.begin().await?;
    let writes = join_all((0..5).map(|number| write(&storage, number)));

    let (written_all, read) = tokio::join!(writes, async {
        sleep(MOMENT).await;
        let read = timeout(Duration::from_secs(1), written(&storage)).await;
        holder.commit().await?;

        Outcome::Ok(read??)
    });

    written_all.into_iter().collect::<Result<(), _>>()?;
    assert!(read?.is_empty());
    Ok(())
}

#[tokio::test]
async fn gives_the_turn_of_a_write_that_left_to_the_next_one() -> Outcome<()> {
    let (_folder, storage) = open(25).await?;
    let holder = storage.begin().await?;
    assert!(timeout(MOMENT, write(&storage, 1)).await.is_err());
    holder.commit().await?;
    write(&storage, 2).await?;

    assert_eq!(written(&storage).await?, [2]);
    Ok(())
}

/// The transaction ended with its error, before the code drops it.
#[tokio::test]
async fn gives_the_turn_of_a_transaction_that_failed_to_the_next_one() -> Outcome<()> {
    let (_folder, storage) = open(25).await?;
    write(&storage, 1).await?;
    let failed = storage.begin().await?;
    assert!(matches!(write(failed.storage(), 1).await, Err(StoreError::Taken(_))));
    timeout(Duration::from_secs(1), write(&storage, 2)).await??;

    assert_eq!(written(&storage).await?, [1, 2]);
    drop(failed);
    Ok(())
}
