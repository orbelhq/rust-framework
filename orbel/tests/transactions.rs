//! Several changes that are all stored, or none of them, on each storage.

use std::error::Error;
use std::sync::mpsc;

use futures_util::FutureExt;
use futures_util::future::{join_all, try_join_all};
use orbel::{Database, Model, Problem, Result, Secret, StatusCode, Storage, StorageError, Table, Transaction, Values};
use serde::{Deserialize, Serialize};
use sqlx::raw_sql;
use tokio::runtime::{Builder, Runtime};
use tokio::task::spawn_blocking;

type Test = std::result::Result<(), Box<dyn Error>>;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Lot {
    id: i64,
    stock: i64,
}

impl Model for Lot {
    const TABLE: &'static str = "lots";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![("stock", self.stock.into())]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Sale {
    id: i64,
    lot_id: i64,
}

impl Model for Sale {
    const TABLE: &'static str = "sales";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![("lot_id", self.lot_id.into())]
    }
}

/// A table with the name of a lock.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Payment {
    id: i64,
}

impl Model for Payment {
    const TABLE: &'static str = "transaction";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        Vec::new()
    }
}

fn in_stock(lot: &Lot) -> Result<()> {
    if lot.stock > 0 { Ok(()) } else { Err(Problem::new(StatusCode::CONFLICT, "Out of stock.")) }
}

const fn take_one(lot: &mut Lot) {
    lot.stock -= 1;
}

/// Takes one from the first lot and sells it.
async fn sell(transaction: &Transaction) -> std::result::Result<(), StorageError> {
    transaction.table::<Lot>().update_if(1, in_stock, take_one).await?;

    transaction.table().create(Sale { id: 0, lot_id: 1 }).await.map(drop)
}

async fn sell_and_commit(storage: &Storage) -> std::result::Result<(), StorageError> {
    let transaction = storage.begin().await?;
    sell(&transaction).await?;

    transaction.commit().await
}

/// The stock of the first lot, and the number of sales.
async fn stored(storage: &Storage) -> std::result::Result<(Option<i64>, u64), StorageError> {
    let lot = Table::<Lot>::new(storage).find(1).await?;

    Ok((lot.map(|lot| lot.stock), Table::<Sale>::new(storage).select().count().await?))
}

async fn stores_what_it_commits(storage: &Storage) -> Test {
    Table::new(storage).create(Lot { id: 0, stock: 5 }).await?;
    sell_and_commit(storage).await?;

    assert_eq!(stored(storage).await?, (Some(4), 1));
    Ok(())
}

async fn forgets_what_it_does_not_commit(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    sell(&transaction).await?;
    // It reads its own changes.
    assert_eq!(transaction.table::<Sale>().select().count().await?, 2);
    assert!(transaction.table::<Sale>().delete(2).await?);
    drop(transaction);

    assert_eq!(stored(storage).await?, (Some(4), 1));
    Ok(())
}

async fn goes_on_without_a_missing_model(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;

    assert!(!transaction.table::<Sale>().delete(9).await?);
    assert!(transaction.table::<Lot>().update(9, |lot| lot.stock = 0).await?.is_none());
    Ok(transaction.commit().await?)
}

async fn ends_with_an_error(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let sales = transaction.table::<Sale>();
    sell(&transaction).await?;
    let refused = transaction.table::<Lot>().delete_if(1, |_| Err(Problem::new(StatusCode::CONFLICT, "Kept."))).await;
    assert!(matches!(refused, Err(StorageError::Refused(_))));

    assert!(matches!(sales.select().count().await, Err(StorageError::Finished)));
    assert!(matches!(transaction.commit().await, Err(StorageError::Finished)));
    is_over(&sales, storage).await
}

/// The transaction of the table is no longer there, and has stored nothing.
async fn is_over(sales: &Table<Sale>, storage: &Storage) -> Test {
    assert!(matches!(sales.delete(1).await, Err(StorageError::Finished)));
    assert_eq!(stored(storage).await?, (Some(4), 1));
    Ok(())
}

/// Twelve buyers at once for a stock of four.
async fn sells_no_more_than_the_stock(storage: &Storage) -> Test {
    let sold = join_all((0..12).map(|_| sell_and_commit(storage))).await;

    assert_eq!(sold.iter().filter(|sold| sold.is_ok()).count(), 4, "{sold:?}");
    assert_eq!(stored(storage).await?, (Some(0), 5));
    Ok(())
}

async fn keep_the_promises(storage: &Storage) -> Test {
    stores_what_it_commits(storage).await?;
    forgets_what_it_does_not_commit(storage).await?;
    goes_on_without_a_missing_model(storage).await?;
    ends_with_an_error(storage).await?;

    sells_no_more_than_the_stock(storage).await
}

#[tokio::test]
async fn keeps_the_promises_in_json_files() -> Test {
    let folder = tempfile::tempdir()?;

    keep_the_promises(&Storage::json(folder.path())).await
}

#[tokio::test]
async fn keeps_the_promises_in_sqlite() -> Test {
    let folder = tempfile::tempdir()?;
    let url = format!("sqlite:{}", folder.path().join("api.sqlite").display());

    keep_the_promises(&database(&url, "INTEGER PRIMARY KEY AUTOINCREMENT").await?).await
}

/// `TEST_DATABASES` names each server, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn keeps_the_promises_in_a_server() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (name, url) = server.split_once('=').ok_or("no address")?;
        keep_the_promises(&database(url, key_of(name)).await?).await?;
    }

    Ok(())
}

fn key_of(server: &str) -> &'static str {
    if server == "mysql" { "BIGINT AUTO_INCREMENT PRIMARY KEY" } else { "BIGSERIAL PRIMARY KEY" }
}

/// The storage of a database with two empty tables, whose `id` is this key.
async fn database(url: &str, key: &str) -> std::result::Result<Storage, Box<dyn Error>> {
    let database = Database::connect(&Secret::new(url)).await?;
    let create = format!(
        "DROP TABLE IF EXISTS lots; DROP TABLE IF EXISTS sales; CREATE TABLE lots (id {key}, stock BIGINT NOT NULL); \
         CREATE TABLE sales (id {key}, lot_id BIGINT NOT NULL)"
    );
    let create = raw_sql(sqlx::AssertSqlSafe(create));

    match &database {
        Database::Sqlite(pool) => create.execute(pool).await.map(drop),
        Database::Postgres(pool) => create.execute(pool).await.map(drop),
        Database::MySql(pool) => create.execute(pool).await.map(drop),
    }?;
    Ok(Storage::Database(database))
}

#[tokio::test]
async fn changes_a_table_named_transaction() -> Test {
    let folder = tempfile::tempdir()?;
    let payments = Table::new(&Storage::json(folder.path()));

    assert_eq!(payments.create(Payment { id: 0 }).await?.id, 1);
    Ok(())
}

#[tokio::test]
async fn hides_what_it_holds() -> Test {
    let folder = tempfile::tempdir()?;
    let transaction = Storage::json(folder.path()).begin().await?;

    assert_eq!(format!("{transaction:?}"), "Transaction { .. }");
    Ok(())
}

/// A change outside of the transaction around it would wait for ever.
#[tokio::test(start_paused = true)]
async fn stops_waiting_for_a_transaction_that_does_not_end() -> Test {
    let folder = tempfile::tempdir()?;
    let storage = Storage::json(folder.path());
    let transaction = storage.begin().await?;
    let late = Table::new(&storage).create(Lot { id: 0, stock: 1 }).await;

    assert!(matches!(late, Err(StorageError::Unavailable(_))));
    assert!(matches!(storage.begin().await, Err(StorageError::Unavailable(_))));
    Ok(transaction.commit().await?)
}

/// The client leaves while its call waits for the only thread that reads the files.
async fn leave_a_call(storage: Storage) -> Test {
    let transaction = storage.begin().await?;
    let (end, busy) = mpsc::channel::<()>();
    spawn_blocking(move || busy.recv());
    let left = transaction.table().create(Lot { id: 0, stock: 1 }).now_or_never();
    drop(end);

    assert!(left.is_none());
    assert!(matches!(transaction.commit().await, Err(StorageError::Finished)));
    Ok(())
}

#[test]
fn ends_with_a_call_that_the_client_leaves() -> Test {
    let folder = tempfile::tempdir()?;

    with_one_thread()?.block_on(leave_a_call(Storage::json(folder.path())))
}

/// Ten transactions and ten changes outside of one, all at once.
async fn sell_and_change(storage: Storage) -> Test {
    let lots = Table::new(&storage);
    lots.create(Lot { id: 0, stock: 20 }).await?;
    let lost = try_join_all((0..10).map(|_| lots.update(1, take_one)));
    tokio::try_join!(try_join_all((0..10).map(|_| sell_and_commit(&storage))), lost)?;

    assert_eq!(stored(&storage).await?, (Some(0), 10));
    Ok(())
}

/// The transaction needs a thread to go on: those who wait for it must leave one.
#[test]
fn never_waits_for_a_thread_that_the_others_keep() -> Test {
    let folder = tempfile::tempdir()?;

    with_one_thread()?.block_on(sell_and_change(Storage::json(folder.path())))
}

/// A runtime with one thread for the files.
fn with_one_thread() -> std::io::Result<Runtime> {
    Builder::new_current_thread().max_blocking_threads(1).enable_all().build()
}
