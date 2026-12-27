//! What a server answers to requests that wait for each other.

use std::error::Error;

use orbel::{Config, Pool, Problem, StatusCode, Storage};
use sqlx::{Executor, raw_sql};
use tokio::sync::Barrier;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

const CREATE: &str = "DROP TABLE IF EXISTS seats; CREATE TABLE seats (id INTEGER PRIMARY KEY, sold INTEGER);
                      INSERT INTO seats (id) VALUES (1), (2)";
const SELL_ONE: &str = "UPDATE seats SET sold = 1 WHERE id = 1";
const SELL_TWO: &str = "UPDATE seats SET sold = 1 WHERE id = 2";

fn assert_unavailable(result: sqlx::Result<()>) {
    assert_eq!(result.err().map(|error| Problem::from(error).status()), Some(StatusCode::SERVICE_UNAVAILABLE));
}

/// Changes a row, waits until the other transaction changed its own, then changes that of the other.
async fn cross<D: sqlx::Database>(
    pool: &sqlx::Pool<D>,
    both: &Barrier,
    statements: [&'static str; 2],
) -> sqlx::Result<()>
where
    for<'c> &'c mut D::Connection: Executor<'c, Database = D>,
{
    let [own, other] = statements;
    let mut changes = pool.begin().await?;
    raw_sql(own).execute(&mut *changes).await?;
    both.wait().await;
    raw_sql(other).execute(&mut *changes).await?;

    changes.commit().await
}

/// The server ends one of the two.
async fn wait_for_each_other<D: sqlx::Database>(pool: &sqlx::Pool<D>) -> Test
where
    for<'c> &'c mut D::Connection: Executor<'c, Database = D>,
{
    raw_sql(CREATE).execute(&mut *pool.acquire().await?).await?;
    let both = Barrier::new(2);
    let (one, other) = tokio::join!(cross(pool, &both, [SELL_ONE, SELL_TWO]), cross(pool, &both, [SELL_TWO, SELL_ONE]));

    assert_unavailable(one.and(other));
    Ok(())
}

/// `late` sets how long it waits, then changes the row that another transaction holds.
async fn wait_too_long<D: sqlx::Database>(pool: &sqlx::Pool<D>, late: &'static str) -> Test
where
    for<'c> &'c mut D::Connection: Executor<'c, Database = D>,
{
    let mut holder = pool.begin().await?;
    raw_sql(SELL_ONE).execute(&mut *holder).await?;
    let mut waiter = pool.begin().await?;

    assert_unavailable(raw_sql(late).execute(&mut *waiter).await.map(drop));
    Ok(())
}

async fn wait(url: &str) -> Test {
    let storage = Storage::new(&Config { database_url: url.parse()?, ..Config::default() });

    match storage.pool()? {
        Pool::Postgres(pool) => {
            wait_for_each_other(pool).await?;
            wait_too_long(pool, "SET LOCAL lock_timeout = 50; UPDATE seats SET sold = 2").await
        }
        Pool::MySql(pool) => {
            wait_for_each_other(pool).await?;
            wait_too_long(pool, "SET innodb_lock_wait_timeout = 1; UPDATE seats SET sold = 2").await
        }
        Pool::Sqlite(_) => Err("not a server".into()),
    }
}

/// `TEST_DATABASES` names each server, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn asks_to_retry_after_a_lock() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_name, url) = server.split_once('=').ok_or("no address")?;
        wait(url).await?;
    }

    Ok(())
}
