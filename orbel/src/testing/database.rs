//! The database of the tests of a project, on the engine of its `DATABASE_URL`.

use std::fmt::Debug;

use sqlx::{AssertSqlSafe, Connection, Database, Encode, Executor, FromRow, IntoArguments, Type, query_as, raw_sql};

use crate::database::{DatabaseUrl, Pool};
use crate::storage::StorageError;

/// How a server gives its database to one client at a time.
struct Server {
    /// How long a client waits for the one before it, in this process or in another one.
    wait: &'static str,
    /// Takes the lock of the database of this name, and asks for what holds its tables: in `MySQL`, itself.
    hold: &'static str,
    /// Erases that place, in one script that the server ends even when the tests are stopped in the middle.
    renew: fn(place: &str) -> String,
}

const POSTGRES: Server = Server {
    wait: "SET lock_timeout = '60s'",
    hold: "SELECT current_schema()::text, pg_advisory_lock(hashtext($1)) IS NOT NULL",
    renew: |place| format!(r#"DROP SCHEMA "{place}" CASCADE; CREATE SCHEMA "{place}""#),
};

const MYSQL: Server = Server {
    wait: "SET lock_wait_timeout = 60",
    hold: "SELECT name, GET_LOCK(CONCAT('orbel.tests.', LEFT(SHA2(name, 256), 40)), 60)
        FROM (SELECT ? AS name) AS tests",
    renew: |place| format!("DROP DATABASE `{place}`; CREATE DATABASE `{place}`"),
};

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
        let name = url.name();
        let lock: Option<Lock> = match Pool::new(&url.outside(), 1) {
            Pool::Sqlite(_) => None,
            Pool::Postgres(pool) => Some(Box::new(held(pool.acquire().await?.detach(), (&POSTGRES, name)).await?)),
            Pool::MySql(pool) => Some(Box::new(held(pool.acquire().await?.detach(), (&MYSQL, name)).await?)),
        };

        Ok(Self { url, _lock: lock })
    }
}

/// The connection, which holds the lock of its database, emptied.
async fn held<C>(mut connection: C, (server, name): (&Server, &str)) -> sqlx::Result<C>
where
    C: Connection,
    for<'own> &'own mut C: Executor<'own, Database = C::Database>,
    for<'row> (String, bool): FromRow<'row, <C::Database as Database>::Row>,
    <C::Database as Database>::Arguments: IntoArguments<C::Database>,
    String: for<'row> Encode<'row, C::Database> + Type<C::Database>,
{
    raw_sql(server.wait).execute(&mut connection).await?;
    let (place, is_held): (String, bool) =
        query_as(server.hold).bind(name.to_owned()).fetch_one(&mut connection).await?;
    is_held.then_some(()).ok_or(sqlx::Error::PoolTimedOut)?;
    // The name of the place is that of the project, not of a client.
    raw_sql(AssertSqlSafe((server.renew)(&place))).execute(&mut connection).await?;

    Ok(connection)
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

    type Outcome<T> = Result<T, Box<dyn Error>>;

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
