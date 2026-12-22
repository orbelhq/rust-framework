//! The tables in a database, whose queries sea-query writes and sqlx runs.

use futures_util::FutureExt;
use sea_query::SelectStatement;
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::{
    AssertSqlSafe, ColumnIndex, Decode, Executor, FromRow, IntoArguments, Pool, Type, query_as_with, query_scalar_with,
    query_with,
};

use super::engine::Engine;
use super::records::{Answer, Change, Check, Query, Records, Result};
use super::statements::{count, delete, insert, select, select_one, select_to_change, update};
use super::{Model, StorageError};
use crate::page::{Page, Paging};

/// The table of a model in the database of this pool.
///
/// A change reads the model back: the database can round a value, such as a date to the second.
pub(super) struct SqlTable<E: Engine>(pub(super) Pool<E>);

impl<E: Engine> SqlTable<E>
where
    SqlxValues: IntoArguments<E>,
    for<'connection> &'connection mut E::Connection: Executor<'connection, Database = E>,
    for<'row> i64: Decode<'row, E> + Type<E>,
    usize: ColumnIndex<E::Row>,
{
    async fn select_page<T: Row<E>>(&self, query: Query, paging: Paging) -> Result<Page<T>> {
        let mut connection = self.0.acquire().await?;
        let (sql, values) = count::<T>(&query).build_sqlx(E::Builder::default());
        let total = query_scalar_with(AssertSqlSafe(sql), values).fetch_one(&mut *connection).await?;
        let mut page = select::<T>(&query);
        page.limit(paging.limit().unsigned_abs()).offset(paging.offset().unsigned_abs());

        Ok(Page::new(rows(&mut *connection, &page).await?, paging.meta(total)))
    }

    async fn select_first<T: Row<E>>(&self, query: Query) -> Result<Option<T>> {
        let mut connection = self.0.acquire().await?;

        Ok(rows(&mut *connection, select::<T>(&query).limit(1)).await?.pop())
    }

    async fn insert<T: Row<E>>(&self, model: T) -> Result<T> {
        let mut transaction = self.0.begin_with(E::BEGIN).await?;
        write(&mut *transaction, &insert(&model)).await?;
        let created = rows(&mut *transaction, &select_one::<T>(E::last_id(T::TABLE))).await?.pop();
        transaction.commit().await?;

        Ok(created.ok_or(sqlx::Error::RowNotFound)?)
    }

    async fn change<T: Row<E>>(&self, id: i64, allow: Check<T>, change: Change<T>) -> Result<Option<T>> {
        let mut transaction = self.0.begin_with(E::BEGIN).await?;
        let Some(mut model) = row_to_change(&mut *transaction, id, allow).await? else { return Ok(None) };
        change(&mut model);
        write(&mut *transaction, &update(id, &model)).await?;
        let stored = rows(&mut *transaction, &select_one::<T>(id)).await?.pop();
        transaction.commit().await?;

        Ok(stored)
    }

    async fn remove<T: Row<E>>(&self, id: i64, allow: Check<T>) -> Result<bool> {
        let mut transaction = self.0.begin_with(E::BEGIN).await?;

        if row_to_change(&mut *transaction, id, allow).await?.is_none() {
            return Ok(false);
        }

        write(&mut *transaction, &delete::<T>(id)).await?;
        transaction.commit().await?;

        Ok(true)
    }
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

/// Runs a statement that changes rows.
async fn write<'connection, E: Engine>(
    connection: impl Executor<'connection, Database = E>,
    statement: &(impl SqlxBinder + Sync),
) -> sqlx::Result<()>
where
    SqlxValues: IntoArguments<E>,
{
    let (sql, values) = statement.build_sqlx(E::Builder::default());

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
    let (sql, values) = statement.build_sqlx(E::Builder::default());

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

    fn first(&self, query: Query) -> Answer<'_, Option<T>> {
        self.select_first(query).boxed()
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
