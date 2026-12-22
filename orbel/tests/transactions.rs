//! Several changes that are all stored, or none of them, on each storage.

use std::error::Error;

use futures_util::future::join_all;
use orbel::{Database, Model, Secret, Storage, StorageError, Table, Transaction, Values};
use serde::{Deserialize, Serialize};
use sqlx::raw_sql;

type Test = Result<(), Box<dyn Error>>;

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

/// The rule of the lots: none is sold without a stock.
#[derive(Debug, thiserror::Error)]
#[error("out of stock")]
struct OutOfStock;

/// Why a sale fails.
#[derive(Debug, thiserror::Error)]
enum SaleError {
    #[error(transparent)]
    OutOfStock(#[from] OutOfStock),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl Lot {
    const fn take_one(&mut self) -> Result<(), OutOfStock> {
        if self.stock == 0 {
            return Err(OutOfStock);
        }

        self.stock -= 1;
        Ok(())
    }
}

/// Takes one from the first lot and sells it.
async fn sell(transaction: &Transaction) -> Result<(), SaleError> {
    transaction.table::<Lot>().try_update(1, Lot::take_one).await??;
    transaction.table().create(Sale { id: 0, lot_id: 1 }).await?;

    Ok(())
}

async fn sell_and_commit(storage: &Storage) -> Result<(), SaleError> {
    let transaction = storage.begin().await?;
    sell(&transaction).await?;

    Ok(transaction.commit().await?)
}

/// The stock of the first lot, and the number of sales.
async fn stored(storage: &Storage) -> Result<(Option<i64>, u64), StorageError> {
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

async fn goes_on_after_a_refusal(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let lots = transaction.table::<Lot>();

    assert!(lots.try_update(1, empty_and_refuse).await?.is_err());
    assert!(lots.try_delete(1, |_| Err(OutOfStock)).await?.is_err());
    transaction.commit().await?;
    assert_eq!(stored(storage).await?, (Some(4), 1));
    Ok(())
}

/// What it changes before it refuses is lost.
const fn empty_and_refuse(lot: &mut Lot) -> Result<(), OutOfStock> {
    lot.stock = 0;

    Err(OutOfStock)
}

async fn ends_with_an_error(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let sales = transaction.table::<Sale>();
    sell(&transaction).await?;
    assert!(transaction.table::<Lot>().select().sort_by(Some("size")).first().await.is_err());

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

    let refused = sold.iter().filter(|sold| matches!(sold, Err(SaleError::OutOfStock(_)))).count();

    assert_eq!((sold.iter().filter(|sold| sold.is_ok()).count(), refused), (4, 8), "{sold:?}");
    assert_eq!(stored(storage).await?, (Some(0), 5));
    Ok(())
}

async fn keep_the_promises(storage: &Storage) -> Test {
    stores_what_it_commits(storage).await?;
    forgets_what_it_does_not_commit(storage).await?;
    goes_on_without_a_missing_model(storage).await?;
    goes_on_after_a_refusal(storage).await?;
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
async fn database(url: &str, key: &str) -> Result<Storage, Box<dyn Error>> {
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
