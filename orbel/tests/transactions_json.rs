//! What the transactions on JSON files do to each other, and to the changes outside of one.

use std::error::Error;
use std::sync::mpsc;

use futures_util::FutureExt;
use futures_util::future::try_join_all;
use orbel::{Model, Storage, StorageError, Table, Values};
use serde::{Deserialize, Serialize};
use tokio::runtime::{Builder, Runtime};
use tokio::task::spawn_blocking;

type Test = Result<(), Box<dyn Error>>;

/// A model whose table has the name of a lock.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Lot {
    id: i64,
    stock: i64,
}

impl Model for Lot {
    const TABLE: &'static str = "transaction";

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
}

impl Model for Sale {
    const TABLE: &'static str = "sales";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        Vec::new()
    }
}

const fn take_one(lot: &mut Lot) {
    lot.stock -= 1;
}

async fn take_one_and_commit(storage: &Storage) -> Result<(), StorageError> {
    let transaction = storage.begin().await?;
    transaction.table().update(1, take_one).await?;
    transaction.table().create(Sale { id: 0 }).await?;

    transaction.commit().await
}

#[tokio::test]
async fn changes_a_table_named_transaction() -> Test {
    let folder = tempfile::tempdir()?;
    let lots = Table::new(&Storage::json(folder.path()));

    assert_eq!(lots.create(Lot { id: 0, stock: 1 }).await?.id, 1);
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
async fn take_all(storage: Storage) -> Test {
    let lots = Table::new(&storage);
    lots.create(Lot { id: 0, stock: 20 }).await?;
    let alone = try_join_all((0..10).map(|_| lots.update(1, take_one)));
    tokio::try_join!(try_join_all((0..10).map(|_| take_one_and_commit(&storage))), alone)?;

    assert_eq!(lots.find(1).await?.map(|lot| lot.stock), Some(0));
    assert_eq!(Table::<Sale>::new(&storage).select().count().await?, 10);
    Ok(())
}

/// The transaction needs a thread to go on: those who wait for it must leave one.
#[test]
fn never_waits_for_a_thread_that_the_others_keep() -> Test {
    let folder = tempfile::tempdir()?;

    with_one_thread()?.block_on(take_all(Storage::json(folder.path())))
}

/// A runtime with one thread for the files.
fn with_one_thread() -> std::io::Result<Runtime> {
    Builder::new_current_thread().max_blocking_threads(1).enable_all().build()
}
