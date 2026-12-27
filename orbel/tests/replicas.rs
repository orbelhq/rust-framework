//! The reads that the code sends to a replica.

use std::error::Error;

use orbel::testing::Client;
use orbel::{
    App, Changed, Check, Config, Model, Paging, Pool, Problem, StatusCode, Storage, StorageError, StoreError, Table,
    Values,
};
use sqlx::raw_sql;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Report {
    id: i64,
}

impl Model for Report {
    type Id = i64;

    const TABLE: &'static str = "replicated_reports";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("pages", 3.into())]
    }
}

/// Runs a statement of the project, as a query of its own.
async fn run(storage: &Storage, statement: &'static str) -> Result<(), StorageError> {
    let ran = match storage.pool()? {
        Pool::Sqlite(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::Postgres(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::MySql(pool) => raw_sql(statement).execute(pool).await.map(drop),
    };

    Ok(ran?)
}

/// The number of reports that the storage reads.
async fn count(storage: &Storage) -> Result<u64, StoreError> {
    let page =
        Table::<Report>::new(storage).select().paginate(Paging::new(1, 1).ok_or(StorageError::Finished)?).await?;

    Ok(page.meta().total)
}

async fn in_memory() -> Result<Storage, Box<dyn Error + Send + Sync>> {
    let storage = Storage::new(&Config { database_url: "sqlite::memory:".parse()?, ..Config::default() });
    run(&storage, "CREATE TABLE replicated_reports (id INTEGER PRIMARY KEY, pages INTEGER)").await?;

    Ok(storage)
}

/// The servers that `TEST_DATABASES` names, as in `databases.rs`. Without it, a test checks nothing.
fn servers() -> Vec<String> {
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();

    named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned())).collect()
}

fn open(url: &str, replica: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    let variables = [("DATABASE_URL", url), ("DATABASE_READ_URL", replica)];

    Ok(Storage::new(&Config::from_variables(&variables.into_iter().collect())?))
}

#[tokio::test]
async fn reads_the_database_itself_without_a_replica() -> Test {
    let storage = in_memory().await?;
    Table::new(&storage).create(Report { id: 0 }).await?;

    assert_eq!(count(&storage.replica()).await?, 1);
    Ok(())
}

#[tokio::test]
async fn refuses_every_write_to_a_replica() -> Test {
    let storage = in_memory().await?;
    let stored = Table::new(&storage).create(Report { id: 0 }).await?;
    let (replica, reports) = (storage.replica(), Table::<Report>::new(&storage.replica()));
    let is_refused = |error: StoreError| matches!(error, StoreError::Storage(StorageError::Replica));

    assert!(reports.create(Report { id: 0 }).await.is_err_and(is_refused));
    assert!(reports.delete(stored.id, Check::default()).await.is_err_and(is_refused));

    let changed = reports.change(stored.id, |_| Ok::<_, StoreError>(())).await;
    assert!(matches!(changed, Err(Changed::Store(StoreError::Storage(StorageError::Replica)))));
    assert!(matches!(replica.begin().await, Err(StorageError::Replica)));
    assert_eq!(Problem::from(StorageError::Replica).status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

#[tokio::test]
async fn reads_in_the_transaction_of_the_database() -> Test {
    let storage = in_memory().await?;
    let transaction = storage.begin().await?;
    Table::new(transaction.storage()).create(Report { id: 0 }).await?;
    let replica = transaction.storage().replica();

    assert_eq!(count(&replica).await?, 1);
    let refused = Table::new(&replica).create(Report { id: 0 }).await;
    assert!(matches!(refused, Err(StoreError::Storage(StorageError::Replica))));
    assert!(matches!(replica.pool(), Err(StorageError::InTransaction)));
    Ok(())
}

/// The server refuses even a write that a query of the project hides.
#[tokio::test]
async fn opens_connections_that_only_read_to_a_replica() -> Test {
    for url in servers() {
        let storage = open(&url, &url)?;
        run(&storage, "DROP TABLE IF EXISTS replicated_reports").await?;
        run(&storage, "CREATE TABLE replicated_reports (id SERIAL PRIMARY KEY, pages BIGINT)").await?;
        run(&storage, "INSERT INTO replicated_reports (pages) VALUES (1)").await?;

        assert!(run(&storage.replica(), "INSERT INTO replicated_reports (pages) VALUES (2)").await.is_err(), "{url}");
        run(&storage, "DROP TABLE replicated_reports").await?;
    }

    Ok(())
}

/// The API is ready all the same: its other routes answer.
#[tokio::test]
async fn answers_503_when_only_the_replica_is_down() -> Test {
    for url in servers() {
        let engine = url.split(':').next().unwrap_or_default();
        let variables =
            [("DATABASE_URL", url.clone()), ("DATABASE_READ_URL", format!("{engine}://api@127.0.0.1:1/api"))];
        let app = App::new(Config::from_variables(&variables.into_iter().collect())?);
        let asked = count(&app.storage().replica()).await;

        assert_eq!(asked.map_err(|error| Problem::from(error).status()), Err(StatusCode::SERVICE_UNAVAILABLE));
        assert_eq!(Client::of(app.build()?).get("/ready").await?.status(), StatusCode::OK);
    }

    Ok(())
}
