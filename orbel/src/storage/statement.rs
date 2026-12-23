//! The statements that are not of a [`Table`](super::Table): those of the sessions and of the idempotency keys.

use sea_query::SelectStatement;
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::mysql::MySqlRow;
use sqlx::postgres::PgRow;
use sqlx::sqlite::SqliteRow;
use sqlx::{AssertSqlSafe, Executor, FromRow, IntoArguments, query_as_with};

use super::connection::{Link, Source};
use super::engine::Engine;
use super::sql::{build, write};
use super::{Storage, StorageError};

type Result<T> = std::result::Result<T, StorageError>;

impl Storage {
    /// Runs a statement that changes rows, in the transaction of the request when it has one.
    pub(crate) async fn execute(&self, statement: &(impl SqlxBinder + Sync)) -> Result<()> {
        match self.link() {
            Link::Sqlite(source) => execute(&source, statement).await,
            Link::Postgres(source) => execute(&source, statement).await,
            Link::MySql(source) => execute(&source, statement).await,
        }
    }

    /// The first row that a statement selects.
    pub(crate) async fn first<R>(&self, statement: &SelectStatement) -> Result<Option<R>>
    where
        R: for<'row> FromRow<'row, SqliteRow>
            + for<'row> FromRow<'row, PgRow>
            + for<'row> FromRow<'row, MySqlRow>
            + Send
            + Unpin,
    {
        match self.link() {
            Link::Sqlite(source) => first(&source, statement).await,
            Link::Postgres(source) => first(&source, statement).await,
            Link::MySql(source) => first(&source, statement).await,
        }
    }
}

async fn execute<E: Engine>(source: &Source<E>, statement: &(impl SqlxBinder + Sync)) -> Result<()>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
{
    let mut connected = source.to_write().await?;
    write(connected.connection(), statement).await?;

    connected.end().await
}

async fn first<E: Engine, R: for<'row> FromRow<'row, E::Row> + Send + Unpin>(
    source: &Source<E>,
    statement: &SelectStatement,
) -> Result<Option<R>>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
{
    let mut connected = source.to_read().await?;
    let (sql, values) = build::<E>(statement);
    let found = query_as_with(AssertSqlSafe(sql), values).fetch_optional(connected.connection()).await?;

    connected.end().await.map(|()| found)
}
