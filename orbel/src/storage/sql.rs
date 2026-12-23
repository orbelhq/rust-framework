//! The tables in a database, whose queries sea-query writes and sqlx runs.

use std::collections::HashMap;

use futures_util::FutureExt;
use sea_query::{Expr, SelectStatement, Values};
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use sqlx::{
    AssertSqlSafe, ColumnIndex, Decode, Executor, FromRow, IntoArguments, Type, query_as_with, query_scalar_with,
    query_with,
};

use super::connection::{Connected, Source};
use super::engine::Engine;
use super::error::refused;
use super::records::{Answer, Change, Query, Records, Result, missing};
use super::statements::{ID, count, delete, insert, select, select_many, select_one, select_to_change, update, value};
use super::{Id as _, Model};
use crate::domain::DomainError;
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

        connected.finish(Page::new(models, paging.meta(total))).await
    }

    async fn select_first<T: Row<E>>(&self, query: Query) -> Result<Option<T>> {
        let mut connected = self.0.to_read().await?;
        let mut models = rows(connected.connection(), select::<T>(&query).limit(1)).await?;

        connected.finish(models.pop()).await
    }

    async fn select_many<T: Row<E>>(&self, ids: Vec<T::Id>) -> Result<HashMap<T::Id, T>> {
        let mut connected = self.0.to_read().await?;
        let found: Vec<T> = rows(connected.connection(), &select_many::<T>(ids)).await?;

        connected.finish(found.into_iter().map(|model| (model.id().clone(), model)).collect()).await
    }

    async fn insert<T: Row<E>>(&self, model: T) -> Result<T> {
        let mut connected = self.0.to_write().await?;
        let given = model.id().given();
        let values = given.clone().map(|id| (ID, id)).into_iter().chain(model.values()).collect();
        let written = write(connected.connection(), &insert::<T>(values)).await;
        written.map_err(|error| refused(&model, error))?;
        let id = given.map_or_else(|| E::last_id(T::TABLE), Expr::from);
        let created = one(connected.connection(), &select_one::<T>(id)).await?;

        connected.finish(created).await
    }

    async fn change<T: Row<E>>(&self, id: T::Id, change: Change<'_, T>) -> Result<T> {
        let mut connected = self.0.to_write().await?;

        let model = match row_to_change(connected.connection(), &id, change).await? {
            Ok(model) => model,
            Err(refusal) => return refuse(connected, refusal).await,
        };

        let written = write(connected.connection(), &update::<T>(&id, model.values())).await;
        written.map_err(|error| refused(&model, error))?;
        let stored = one(connected.connection(), &select_one::<T>(value(&id))).await?;

        connected.finish(stored).await
    }

    async fn remove<T: Row<E>>(&self, id: T::Id, allow: Change<'_, T>) -> Result<()> {
        let mut connected = self.0.to_write().await?;

        if let Err(refusal) = row_to_change(connected.connection(), &id, allow).await? {
            return refuse(connected, refusal).await;
        }

        write(connected.connection(), &delete::<T>(&id)).await?;
        connected.finish(()).await
    }
}

/// Ends a call that a rule refuses: nothing was written, and a shared transaction goes on.
async fn refuse<E: Engine, T: Send>(connected: Connected<E>, refusal: DomainError) -> Result<T> {
    connected.finish(Err(refusal)).await?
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

/// The model of the id, changed, that no other transaction changes before the end of this one. The refusal, of `change`
/// or because the model does not exist, is the inner error.
async fn row_to_change<'connection, E: Engine, T: Row<E>>(
    connection: impl Executor<'connection, Database = E>,
    id: &T::Id,
    change: Change<'_, T>,
) -> sqlx::Result<Result<T>>
where
    SqlxValues: IntoArguments<E>,
{
    let found = rows::<E, T>(connection, &select_to_change::<T>(id)).await?.pop();

    let found = found.ok_or_else(|| missing::<T>(id));

    Ok(found.and_then(|mut model| change(&mut model).map(|()| model)))
}

/// The statement in the SQL of the database, and its values.
pub(super) fn build<E: Engine>(statement: &impl SqlxBinder) -> (String, SqlxValues) {
    let (sql, SqlxValues(Values(values))) = statement.build_sqlx(E::Builder::default());

    (sql, SqlxValues(Values(values.into_iter().map(E::value).collect())))
}

/// Runs a statement that changes rows.
pub(super) async fn write<'connection, E: Engine>(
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

/// The model that this transaction has just written.
async fn one<'connection, E: Engine, T: Row<E>>(
    connection: impl Executor<'connection, Database = E>,
    statement: &SelectStatement,
) -> sqlx::Result<T>
where
    SqlxValues: IntoArguments<E>,
{
    rows(connection, statement).await?.pop().ok_or(sqlx::Error::RowNotFound)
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

    fn find(&self, ids: Vec<T::Id>) -> Answer<'_, HashMap<T::Id, T>> {
        self.select_many(ids).boxed()
    }

    fn create(&self, model: T) -> Answer<'_, T> {
        self.insert(model).boxed()
    }

    fn change<'call>(&'call self, id: T::Id, change: Change<'call, T>) -> Answer<'call, T> {
        self.change(id, change).boxed()
    }

    fn delete<'call>(&'call self, id: T::Id, allow: Change<'call, T>) -> Answer<'call, ()> {
        self.remove(id, allow).boxed()
    }
}
