//! The database of the tests of a project, on the engine of its `DATABASE_URL`.

#[cfg(any(feature = "postgres", feature = "mysql"))]
mod server;

use std::fmt::Debug;

use crate::database::{DatabaseUrl, Pool};
use crate::storage::StorageError;

/// The connection that holds the lock of a database, whatever its server: the lock ends with it.
type Lock = Box<dyn Debug + Send + Sync>;

/// The empty database of one client: in memory with `SQLite`, `shop_test` beside `shop` on a server.
#[derive(Debug)]
pub(super) struct TestDatabase {
    pub(super) url: DatabaseUrl,
    /// None in memory, where no other client sees the database.
    _lock: Option<Lock>,
}

impl TestDatabase {
    /// Empties the database of the tests, once no other client has it, for the migrations to write it again: a test
    /// sees the rows that they add, and none of another test.
    pub(super) async fn new(project: &DatabaseUrl) -> Result<Self, StorageError> {
        let url = project.of_tests();
        let lock: Option<Lock> = match Pool::new(&url.outside(), 1) {
            #[cfg(feature = "sqlite")]
            Pool::Sqlite(pool) => {
                pool.close().await;
                None
            }
            #[cfg(feature = "postgres")]
            Pool::Postgres(pool) => {
                Some(Box::new(server::held(pool.acquire().await?.detach(), (&server::POSTGRES, url.name())).await?))
            }
            #[cfg(feature = "mysql")]
            Pool::MySql(pool) => {
                Some(Box::new(server::held(pool.acquire().await?.detach(), (&server::MYSQL, url.name())).await?))
            }
        };

        Ok(Self { url, _lock: lock })
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::Duration;

    use sqlx::{AssertSqlSafe, raw_sql};
    use tokio::time::{sleep, timeout};

    use super::TestDatabase;
    use crate::database::{DatabaseUrl, Pool};
    use crate::storage::StorageError;

    type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

    /// Runs a statement in a database.
    async fn run(url: &DatabaseUrl, statement: String) -> Result<(), StorageError> {
        let statement = raw_sql(AssertSqlSafe(statement));

        match Pool::new(url, 1) {
            Pool::Sqlite(pool) => statement.execute(&pool).await.map(drop)?,
            Pool::Postgres(pool) => statement.execute(&pool).await.map(drop)?,
            Pool::MySql(pool) => statement.execute(&pool).await.map(drop)?,
        }

        Ok(())
    }

    /// Refused when the table is there already.
    async fn create_table(database: &TestDatabase) -> Result<(), StorageError> {
        run(&database.url, String::from("CREATE TABLE notes (id INTEGER)")).await
    }

    async fn is_empty_for_one_client_at_a_time(project: DatabaseUrl) -> Outcome<()> {
        let first = TestDatabase::new(&project).await?;
        create_table(&first).await?;
        let waiting = tokio::spawn(async move { TestDatabase::new(&project).await });
        sleep(Duration::from_millis(100)).await;

        assert!(!waiting.is_finished());
        drop(first);
        let second = timeout(Duration::from_secs(10), waiting).await???;

        // The table of the first client is gone.
        create_table(&second).await?;
        Ok(())
    }

    #[tokio::test]
    async fn is_in_memory_with_sqlite() -> Outcome<()> {
        let [first, second] =
            [TestDatabase::new(&DatabaseUrl::default()).await?, TestDatabase::new(&"sqlite::memory:".parse()?).await?];

        create_table(&first).await?;
        create_table(&second).await?;
        Ok(())
    }

    /// `TEST_DATABASES` names each server, as in `tests/databases.rs`, Without it, this test checks nothing.
    #[tokio::test]
    async fn is_beside_that_of_the_project_on_a_server() -> Outcome<()> {
        for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
            let (_name, url) = server.split_once('=').ok_or("no address")?;
            let project: DatabaseUrl = url.parse()?;
            let (_server, name) = url.rsplit_once('/').ok_or("no database")?;
            // Refused when a run before this one has created it.
            run(&project, format!("CREATE DATABASE {name}_test")).await.unwrap_or_default();

            is_empty_for_one_client_at_a_time(project).await?;
        }

        Ok(())
    }
}
