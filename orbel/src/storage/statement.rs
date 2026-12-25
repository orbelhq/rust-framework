//! The statements that are not of a [`Table`](super::Table): those of the sessions and of the idempotency keys.

use sea_query::{Expr, ExprTrait, Query, SelectStatement};
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::{AssertSqlSafe, Executor, FromRow, IntoArguments, query_as_with};

use super::connection::{Link, Source};
use super::engine::{Engine, on_engine};
use super::row::FromAnyRow;
use super::sql::{build, write};
use super::{Storage, StorageError};

/// The rows that one transaction deletes: few enough for the other writes to go on beside it.
const BATCH: u64 = 1000;

type Result<T> = std::result::Result<T, StorageError>;

impl Storage {
    /// Runs a statement that changes rows, in the transaction of the request when it has one.
    pub(crate) async fn execute(&self, statement: &(impl SqlxBinder + Sync)) -> Result<()> {
        on_engine!(Link, self.to_write()?.link(), |source| execute(&source, statement).await)
    }

    /// The first row that a statement selects.
    pub(crate) async fn first<R: FromAnyRow + Send>(&self, statement: &SelectStatement) -> Result<Option<R>> {
        Ok(self.all(statement).await?.pop())
    }

    async fn all<R: FromAnyRow + Send>(&self, statement: &SelectStatement) -> Result<Vec<R>> {
        on_engine!(Link, self.link(), |source| all(&source, statement).await)
    }

    /// Deletes the rows of a table, by their `id`, whose `expires_at` is not after `now`, a batch at a time.
    ///
    /// The rows are found first, without a lock: `MySQL` would lock what is around them, and one statement for them all
    /// would hold every write of the table until its end.
    pub(crate) async fn purge(&self, table: &'static str, now: i64) -> Result<()> {
        let expired = || Expr::col("expires_at").lte(now);
        let mut some = Query::select();
        some.column("id").from(table).and_where(expired()).limit(BATCH);

        loop {
            let ids: Vec<(String,)> = self.all(&some).await?;

            if ids.is_empty() {
                return Ok(());
            }

            let chosen = Expr::col("id").is_in(ids.into_iter().map(|(id,)| id));
            self.execute(Query::delete().from_table(table).and_where(chosen).and_where(expired())).await?;
        }
    }
}

async fn execute<E: Engine>(source: &Source<E>, statement: &(impl SqlxBinder + Sync)) -> Result<()>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
{
    let mut connected = source.to_write().await?;
    write(&mut connected, statement).await?;

    connected.end().await
}

async fn all<E: Engine, R: for<'row> FromRow<'row, E::Row> + Send + Unpin>(
    source: &Source<E>,
    statement: &SelectStatement,
) -> Result<Vec<R>>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
{
    let mut connected = source.to_read().await?;
    let (sql, values) = build::<E>(statement);
    let selected = query_as_with(AssertSqlSafe(sql), values);
    let found = connected.patience.wait(selected.fetch_all(connected.connection())).await?;

    connected.end().await.map(|()| found)
}
