//! The tables in a database, whose queries sea-query writes and sqlx runs.

use futures_util::FutureExt;
use sea_query::{SelectStatement, Values};
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::{
    AssertSqlSafe, ColumnIndex, Decode, Executor, FromRow, IntoArguments, Type, query_as_with, query_scalar_with,
    query_with,
};

use super::columns::columns;
use super::connection::Source;
use super::engine::Engine;
use super::records::{Answer, Change, Check, Query, Records, Result};
use super::statements::{count, delete, insert, select, select_one, select_to_change, update};
use super::{Model, StorageError};
use crate::page::{Page, Paging};

/// The table of a model in a database.
///
/// A change reads the model back: the database can round a value, such as a date to the second.
pub(super) struct SqlTable<E: Engine>(pub(super) Source<E>);

impl<E: Engine> SqlTable<E>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
    for<'row> i64: Decode<'row, E> + Type<E>,
    usize: ColumnIndex<E::Row>,
{
    async fn select_page<T: Row<E>>(&self, query: Query, paging: Paging) -> Result<Page<T>> {
        let mut connected = self.0.to_read().await?;
        let total = total::<E, T>(connected.connection(), &query).await?;
        let mut page = select::<T>(&query);
        page.limit(paging.limit().unsigned_abs()).offset(paging.offset().unsigned_abs());
        let models = rows(connected.connection(), &page).await?;

        connected.finish().await.map(|()| Page::new(models, paging.meta(total)))
    }

    async fn select_some<T: Row<E>>(&self, query: Query, limit: u32) -> Result<Vec<T>> {
        let mut connected = self.0.to_read().await?;
        let models = rows(connected.connection(), select::<T>(&query).limit(limit.into())).await?;

        connected.finish().await.map(|()| models)
    }

    async fn count_all<T: Row<E>>(&self, query: Query) -> Result<u64> {
        let mut connected = self.0.to_read().await?;
        let total = total::<E, T>(connected.connection(), &query).await?;

        // It is never negative.
        connected.finish().await.map(|()| total.unsigned_abs())
    }

    async fn insert<T: Row<E>>(&self, model: T) -> Result<T> {
        let mut connected = self.0.to_write().await?;
        write(connected.connection(), &insert::<T>(columns(&model)?)).await?;
        let created = rows(connected.connection(), &select_one::<T>(E::last_id(T::TABLE))).await?.pop();
        let created = created.ok_or(sqlx::Error::RowNotFound)?;

        connected.finish().await.map(|()| created)
    }

    async fn change<T: Row<E>>(&self, id: i64, allow: Check<T>, change: Change<T>) -> Result<Option<T>> {
        let mut connected = self.0.to_write().await?;
        let Some(mut model) = row_to_change(connected.connection(), id, allow).await? else {
            connected.finish().await?;

            return Ok(None);
        };
        change(&mut model);
        write(connected.connection(), &update::<T>(id, columns(&model)?)).await?;
        let stored = rows(connected.connection(), &select_one::<T>(id)).await?.pop();

        connected.finish().await.map(|()| stored)
    }

    async fn remove<T: Row<E>>(&self, id: i64, allow: Check<T>) -> Result<bool> {
        let mut connected = self.0.to_write().await?;

        if row_to_change(connected.connection(), id, allow).await?.is_none() {
            connected.finish().await?;

            return Ok(false);
        }

        write(connected.connection(), &delete::<T>(id)).await?;
        connected.finish().await.map(|()| true)
    }
}

/// The number of models of the query.
async fn total<'connection, E: Engine, T: Model>(
    connection: impl Executor<'connection, Database = E>,
    query: &Query,
) -> sqlx::Result<i64>
where
    SqlxValues: IntoArguments<E>,
    for<'row> i64: Decode<'row, E> + Type<E>,
    usize: ColumnIndex<E::Row>,
{
    let (sql, values) = build::<E>(&count::<T>(query));

    query_scalar_with(AssertSqlSafe(sql), values).fetch_one(connection).await
}

/// The model of the id, that no other transaction changes before the end of this one, unless `allow` refuses it.
async fn row_to_change<'connection, E: Engine, T: Row<E>>(
    connection: impl Executor<'connection, Database = E>,
    id: i64,
    allow: Check<T>,
) -> Result<Option<T>>
where
    SqlxValues: IntoArguments<E>,
{
    let found = rows(connection, &select_to_change::<T>(id)).await?.pop();
    found.as_ref().map_or(Ok(()), allow).map_err(StorageError::Refused)?;

    Ok(found)
}

/// The statement in the SQL of the database, and its values.
fn build<E: Engine>(statement: &impl SqlxBinder) -> (String, SqlxValues) {
    let (sql, SqlxValues(Values(values))) = statement.build_sqlx(E::Builder::default());

    (sql, SqlxValues(Values(values.into_iter().map(E::value).collect())))
}

/// Runs a statement that changes rows.
async fn write<'connection, E: Engine>(
    connection: impl Executor<'connection, Database = E>,
    statement: &(impl SqlxBinder + Sync),
) -> sqlx::Result<()>
where
    SqlxValues: IntoArguments<E>,
{
    let (sql, values) = build::<E>(statement);

    query_with(AssertSqlSafe(sql), values).execute(connection).await.map(drop)
}

/// A model that a row of this database holds.
pub(super) trait Row<E: Engine>: Model + for<'row> FromRow<'row, E::Row> {}

impl<E: Engine, T: Model + for<'row> FromRow<'row, E::Row>> Row<E> for T {}

/// The models that the statement selects.
async fn rows<'connection, E: Engine, T: Row<E>>(
    connection: impl Executor<'connection, Database = E>,
    statement: &SelectStatement,
) -> sqlx::Result<Vec<T>>
where
    SqlxValues: IntoArguments<E>,
{
    let (sql, values) = build::<E>(statement);

    query_as_with(AssertSqlSafe(sql), values).fetch_all(connection).await
}

impl<E: Engine, T: Row<E>> Records<T> for SqlTable<E>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
    for<'row> i64: Decode<'row, E> + Type<E>,
    usize: ColumnIndex<E::Row>,
{
    fn page(&self, query: Query, paging: Paging) -> Answer<'_, Page<T>> {
        self.select_page(query, paging).boxed()
    }

    fn take(&self, query: Query, limit: u32) -> Answer<'_, Vec<T>> {
        self.select_some(query, limit).boxed()
    }

    fn count(&self, query: Query) -> Answer<'_, u64> {
        self.count_all::<T>(query).boxed()
    }

    fn create(&self, model: T) -> Answer<'_, T> {
        self.insert(model).boxed()
    }

    fn update(&self, id: i64, allow: Check<T>, change: Change<T>) -> Answer<'_, Option<T>> {
        self.change(id, allow, change).boxed()
    }

    fn delete(&self, id: i64, allow: Check<T>) -> Answer<'_, bool> {
        self.remove(id, allow).boxed()
    }
}
