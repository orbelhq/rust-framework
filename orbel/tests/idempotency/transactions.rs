//! The transaction of an idempotent route, which every table of its handler joins.

use orbel::{
    App, Model, NoContent, Pool, Precondition, Problem, Result, Routes, State, StatusCode, StorageError, StoreError,
    Table, Values, post,
};

use crate::api::{Bank, Outcome, Payments, run, with_key};

/// A model whose table no migration creates.
#[derive(Debug, Clone, sqlx::FromRow)]
struct Unknown {
    id: i64,
}

impl Model for Unknown {
    type Id = i64;

    const TABLE: &'static str = "unknown";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        Vec::new()
    }
}

/// Writes in a transaction of its own, which is a part of that of the request, then fails after it.
async fn fail_after_a_commit(State(payments): State<Payments>) -> Result<NoContent> {
    commit(&payments).await?;

    Err(Problem::new(StatusCode::CONFLICT, "No."))
}

async fn commit(payments: &Payments) -> std::result::Result<(), StoreError> {
    let transaction = payments.storage.begin().await?;
    Payments::new(transaction.storage()).add(1).await?;

    Ok(transaction.commit().await?)
}

async fn commit_twice(State(payments): State<Payments>) -> Result<NoContent> {
    commit(&payments).await?;
    commit(&payments).await?;

    Ok(NoContent)
}

/// Leaves a part without its commit, and answers as if nothing were wrong.
async fn forget(State(payments): State<Payments>) -> Result<NoContent> {
    let transaction = payments.storage.begin().await?;
    payments.add(1).await?;
    drop(transaction);

    match payments.storage.begin().await?.commit().await {
        Err(StorageError::Finished) => Ok(NoContent),
        other => Err(Problem::new(StatusCode::CONFLICT, format!("{other:?}"))),
    }
}

/// Commits a part whose write was refused, which empties the transaction of the request.
async fn commit_a_failure(State(payments): State<Payments>) -> Result<NoContent> {
    let transaction = payments.storage.begin().await?;
    Table::new(transaction.storage())
        .create(Unknown { id: 0 })
        .await
        .map_or(Ok(()), |_| Err(Problem::internal("kept")))?;

    match transaction.commit().await {
        Err(StorageError::Finished) => Err(Problem::new(StatusCode::CONFLICT, "Nothing was stored.")),
        other => Err(Problem::internal(format!("{other:?}"))),
    }
}

/// Asks for what would leave the transaction.
async fn go_out(State(payments): State<Payments>) -> Result<NoContent> {
    let transaction = payments.storage.begin().await?;
    match payments.storage.pool() {
        Err(StorageError::InTransaction) => Ok(transaction.commit().await.map(|()| NoContent)?),
        other => Err(Problem::internal(format!("{other:?}"))),
    }
}

/// Reads by the replica the row that the request adds.
async fn read_by_the_replica(State(payments): State<Payments>) -> Result<NoContent> {
    let replica = Payments::new(&payments.storage.replica());
    let before = replica.total().await.map_err(Problem::internal)?;
    payments.add(1).await?;
    let added = replica.total().await.map_err(Problem::internal)? - before;

    if added == 1 { Ok(NoContent) } else { Err(Problem::new(StatusCode::CONFLICT, "The replica misses the row.")) }
}

/// A task of its own is not in the transaction.
async fn spawn_a_task(State(payments): State<Payments>) -> Result<NoContent> {
    let pool = tokio::spawn(async move { payments.storage.pool().map(drop) });
    pool.await.map_err(Problem::internal)??;

    Ok(NoContent)
}

pub(crate) fn parts(payments: Payments) -> Routes {
    Routes::new([
        post("/failed", fail_after_a_commit).idempotent(),
        post("/committed", commit_twice).idempotent(),
        post("/forgotten", forget).idempotent(),
        post("/broken", commit_a_failure).idempotent(),
        post("/outside", go_out).idempotent(),
        post("/replicas", read_by_the_replica).idempotent(),
        post("/tasks", spawn_a_task).idempotent(),
    ])
    .with_state(payments)
}

/// The statuses of a route, called twice with a key, and the number of the rows that it added.
async fn ends(bank: &Bank, path: &str) -> Outcome<([StatusCode; 2], u64)> {
    let before = bank.payments.total().await?;
    let client = with_key(&bank.client, "a")?;
    let first = client.post(path, &()).await?;
    let second = client.post(path, &()).await?;

    Ok(([first.status(), second.status()], bank.payments.total().await? - before))
}

pub(crate) async fn join_the_transactions(bank: &Bank) -> Outcome<()> {
    assert_eq!(ends(bank, "/committed").await?, ([StatusCode::NO_CONTENT; 2], 2));
    assert_eq!(ends(bank, "/failed").await?, ([StatusCode::CONFLICT; 2], 0));
    assert_eq!(ends(bank, "/forgotten").await?, ([StatusCode::INTERNAL_SERVER_ERROR; 2], 0));
    assert_eq!(ends(bank, "/broken").await?, ([StatusCode::CONFLICT; 2], 0));
    assert_eq!(ends(bank, "/outside").await?, ([StatusCode::NO_CONTENT; 2], 0));
    assert_eq!(ends(bank, "/replicas").await?, ([StatusCode::NO_CONTENT; 2], 1));
    assert_eq!(ends(bank, "/tasks").await?, ([StatusCode::NO_CONTENT; 2], 0));
    Ok(())
}

#[tokio::test]
async fn joins_the_transactions_of_the_handler() -> Outcome<()> {
    join_the_transactions(&Bank::with(|_, payments| parts(payments)).await?).await
}

/// Closes the database, then refuses the request.
async fn close(State(payments): State<Payments>) -> Result<NoContent> {
    let pool = tokio::spawn(async move { payments.storage.pool().cloned() }).await.map_err(Problem::internal)??;
    let Pool::Sqlite(pool) = pool else { return Ok(NoContent) };
    drop(tokio::spawn(async move { pool.close().await }));
    tokio::task::yield_now().await;

    Err(Problem::new(StatusCode::CONFLICT, "Closed."))
}

/// The key stays taken until the end of its lease: the client still gets the answer of the handler.
#[tokio::test]
async fn answers_without_the_database_that_keeps_the_key() -> Outcome<()> {
    let routes = |_: &App, payments| Routes::new([post("/closed", close).idempotent()]).with_state(payments);
    let bank = Bank::with(routes).await?;

    assert_eq!(with_key(&bank.client, "a")?.post("/closed", &()).await?.at("/detail")?, "Closed.");
    Ok(())
}

/// How long the key of the request that runs is taken, in seconds. The request then ends.
async fn lease(payments: &Payments) -> Outcome<i64> {
    let sql = "SELECT expires_at - CAST(strftime('%s', 'now') AS INTEGER) FROM idempotency_keys";
    let Pool::Sqlite(pool) = payments.storage.pool()? else { return Err("not a file".into()) };
    payments.started.notified().await;
    let lease = sqlx::query_scalar(sql).fetch_one(pool).await;
    payments.go_on.notify_one();

    Ok(lease?)
}

/// A crash keeps the key of its request for a minute, or for the lease of the route.
#[tokio::test]
async fn takes_a_key_for_its_lease() -> Outcome<()> {
    for (path, seconds) in [("/slow", 50..=60), ("/leased", 30..=40)] {
        let bank = Bank::open().await?;
        let client = with_key(&bank.client, "a")?;
        let (answer, lease) = tokio::join!(client.post(path, &()), lease(&bank.payments));

        assert_eq!(answer?.status(), StatusCode::OK);
        assert!(seconds.contains(&lease?), "{path}");
    }

    Ok(())
}

/// Without its table, the route answers an error and runs nothing.
#[tokio::test]
async fn needs_its_table() -> Outcome<()> {
    let bank = Bank::open().await?;
    run(&bank.payments.storage, "DROP TABLE idempotency_keys").await?;

    assert_eq!(bank.pay("a", 5).await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!((bank.payments.runs(), bank.client.api().prune().await.is_err()), (0, true));
    Ok(())
}

#[tokio::test]
async fn needs_no_table_without_an_idempotent_route() -> Outcome<()> {
    let bank = Bank::with(|_, payments| Routes::new([post("/free", close)]).with_state(payments)).await?;
    run(&bank.payments.storage, "DROP TABLE idempotency_keys").await?;

    Ok(bank.client.api().prune().await?)
}

async fn write_unchecked(State(payments): State<Payments>, _: Precondition) -> Result<NoContent> {
    payments.add(1).await?;

    Ok(NoContent)
}

/// The `500` of a forgotten `If-Match` stores nothing of the write.
#[tokio::test]
async fn stores_nothing_of_a_write_that_forgets_its_condition() -> Outcome<()> {
    let routes = |payments| Routes::new([post("/forgotten", write_unchecked).idempotent()]).with_state(payments);
    let bank = Bank::with(|_, payments| routes(payments)).await?;
    let client = with_key(&bank.client, "a")?;
    let answer = client.clone().with_header(orbel::header::IF_MATCH, "\"1\"".parse()?).post("/forgotten", &()).await?;

    assert_eq!((answer.status(), bank.payments.total().await?), (StatusCode::INTERNAL_SERVER_ERROR, 0));
    assert_eq!(client.post("/forgotten", &()).await?.status(), StatusCode::NO_CONTENT);
    assert_eq!(bank.payments.total().await?, 1);
    Ok(())
}
