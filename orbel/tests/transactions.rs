//! Several changes that are all stored, or none of them, on each database.

use std::error::Error;

use futures_util::future::join_all;
use orbel::{
    Changed, Check, Config, Connection, Model, Paging, Pool, Storage, StorageError, StoreError, Table, Values,
};
use sqlx::raw_sql;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Lot {
    id: i64,
    stock: i64,
}

impl Model for Lot {
    type Id = i64;

    const TABLE: &'static str = "lots";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("stock", self.stock.into())]
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct Sale {
    id: i64,
    lot_id: i64,
}

impl Model for Sale {
    type Id = i64;

    const TABLE: &'static str = "sales";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("lot_id", self.lot_id.into())]
    }
}

impl Lot {
    fn take_one(&mut self) -> Result<(), StoreError> {
        if self.stock == 0 {
            return Err(StoreError::refused("The lot is out of stock."));
        }

        self.stock -= 1;
        Ok(())
    }
}

/// Takes one from the first lot and sells it.
async fn sell(storage: &Storage) -> Result<(), StoreError> {
    let lot = Table::new(storage).change(1, Lot::take_one).await?;
    Table::new(storage).create(Sale { id: 0, lot_id: lot.id }).await?;

    Ok(())
}

async fn sell_and_commit(storage: &Storage) -> Result<(), StoreError> {
    let transaction = storage.begin().await?;
    sell(transaction.storage()).await?;

    Ok(transaction.commit().await?)
}

/// The stock of the first lot, and the number of sales.
async fn stored(storage: &Storage) -> Result<(i64, u64), StoreError> {
    let lot = Table::<Lot>::new(storage).find(1).await?;

    Ok((lot.stock, Table::<Sale>::new(storage).select().paginate(Paging::default()).await?.meta().total))
}

async fn stores_what_it_commits(storage: &Storage) -> Test {
    Table::new(storage).create(Lot { id: 0, stock: 5 }).await?;
    sell_and_commit(storage).await?;

    assert_eq!(stored(storage).await?, (4, 1));
    Ok(())
}

async fn forgets_what_it_does_not_commit(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let sales = Table::<Sale>::new(transaction.storage());
    sell(transaction.storage()).await?;
    // It reads its own changes.
    let last = sales.select().first().await?.ok_or("no sale")?;
    assert_eq!(sales.select().paginate(Paging::default()).await?.meta().total, 2);
    sales.delete(last.id, Check::default()).await?;
    drop(transaction);

    assert_eq!(stored(storage).await?, (4, 1));
    Ok(())
}

/// A query of the project is part of the transaction, as the changes of its tables.
async fn runs_a_query_of_its_own(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let sql = "UPDATE lots SET stock = 0";

    let emptied = match transaction.connection().await? {
        Connection::Sqlite(mut one) => raw_sql(sql).execute(&mut **one).await.map(drop),
        Connection::Postgres(mut one) => raw_sql(sql).execute(&mut **one).await.map(drop),
        Connection::MySql(mut one) => raw_sql(sql).execute(&mut **one).await.map(drop),
    };

    assert!(emptied.is_ok());
    assert_eq!(Table::<Lot>::new(transaction.storage()).find(1).await?.stock, 0);
    drop(transaction);
    assert_eq!(stored(storage).await?, (4, 1));
    Ok(())
}

async fn goes_on_after_a_refusal(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let lots = Table::<Lot>::new(transaction.storage());

    assert!(matches!(lots.change(1, empty_and_refuse).await, Err(Changed::Refused(StoreError::Refused(_)))));
    assert!(matches!(lots.delete(1, Check::new(|_| Err(refusal()))).await, Err(StoreError::Refused(_))));
    assert!(matches!(lots.delete(9, Check::default()).await, Err(StoreError::NotFound { .. })));
    assert!(matches!(lots.change(9, Lot::take_one).await, Err(Changed::Store(StoreError::NotFound { .. }))));
    lots.change(1, Lot::take_one).await?;
    transaction.commit().await?;
    assert_eq!(stored(storage).await?, (3, 1));
    Ok(())
}

/// What it changes before it refuses is lost.
fn empty_and_refuse(lot: &mut Lot) -> Result<(), StoreError> {
    lot.stock = 0;

    Err(refusal())
}

fn refusal() -> StoreError {
    StoreError::refused("No.")
}

async fn has_no_transaction_inside(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;

    assert!(matches!(transaction.storage().begin().await, Err(StorageError::InTransaction)));
    assert!(matches!(transaction.storage().pool(), Err(StorageError::InTransaction)));
    assert_eq!(format!("{transaction:?}"), "Transaction { .. }");
    Ok(transaction.commit().await?)
}

const fn is_finished<T>(answer: &Result<T, StoreError>) -> bool {
    matches!(answer, Err(StoreError::Storage(StorageError::Finished)))
}

async fn ends_with_an_error(storage: &Storage) -> Test {
    let transaction = storage.begin().await?;
    let sales = Table::<Sale>::new(transaction.storage());
    sell(transaction.storage()).await?;
    assert!(sales.select().sort_by(Some("size")).first().await.is_err());

    assert!(is_finished(&sales.select().first().await));
    assert!(matches!(transaction.connection().await, Err(StorageError::Finished)));
    assert!(matches!(transaction.commit().await, Err(StorageError::Finished)));
    is_over(&sales, storage).await
}

/// The transaction of the table is no longer there, and has stored nothing.
async fn is_over(sales: &Table<Sale>, storage: &Storage) -> Test {
    assert!(is_finished(&sales.delete(1, Check::default()).await));
    assert_eq!(stored(storage).await?, (3, 1));
    Ok(())
}

/// Twelve buyers at once for a stock of three.
async fn sells_no_more_than_the_stock(storage: &Storage) -> Test {
    let sold = join_all((0..12).map(|_| sell_and_commit(storage))).await;

    let refused = sold.iter().filter(|sold| matches!(sold, Err(StoreError::Refused(_)))).count();

    assert_eq!((sold.iter().filter(|sold| sold.is_ok()).count(), refused), (3, 9), "{sold:?}");
    assert_eq!(stored(storage).await?, (0, 4));
    Ok(())
}

async fn keep_the_promises(storage: &Storage) -> Test {
    stores_what_it_commits(storage).await?;
    forgets_what_it_does_not_commit(storage).await?;
    runs_a_query_of_its_own(storage).await?;
    goes_on_after_a_refusal(storage).await?;
    has_no_transaction_inside(storage).await?;
    ends_with_an_error(storage).await?;

    sells_no_more_than_the_stock(storage).await
}

#[tokio::test]
async fn keeps_the_promises_in_sqlite() -> Test {
    let folder = tempfile::tempdir()?;
    let url = format!("sqlite:{}", folder.path().join("api.sqlite").display());

    keep_the_promises(&database(&url, "INTEGER PRIMARY KEY AUTOINCREMENT").await?).await
}

#[tokio::test]
async fn writes_in_a_task_that_may_change_threads() -> Test {
    let lots = Table::<Lot>::new(&database("sqlite::memory:", "INTEGER PRIMARY KEY AUTOINCREMENT").await?);
    let id = lots.create(Lot { id: 0, stock: 1 }).await?.id;
    let writes = async move {
        let refused = lots.change(id, empty_and_refuse).await;
        lots.delete(id, Check::default()).await.map(|()| refused)
    };

    assert!(matches!(tokio::spawn(writes).await??, Err(Changed::Refused(_))));
    Ok(())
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
async fn database(url: &str, key: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    let storage = Storage::new(&Config { database_url: url.parse()?, ..Config::default() });
    let create = format!(
        "DROP TABLE IF EXISTS lots; DROP TABLE IF EXISTS sales; CREATE TABLE lots (id {key}, stock BIGINT NOT NULL); \
         CREATE TABLE sales (id {key}, lot_id BIGINT NOT NULL)"
    );
    let create = raw_sql(sqlx::AssertSqlSafe(create));

    match storage.pool()? {
        Pool::Sqlite(pool) => create.execute(pool).await.map(drop),
        Pool::Postgres(pool) => create.execute(pool).await.map(drop),
        Pool::MySql(pool) => create.execute(pool).await.map(drop),
    }?;
    Ok(storage)
}
