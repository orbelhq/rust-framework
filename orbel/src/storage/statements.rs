//! The statements of the tables, which each database writes in its own SQL.

use sea_query::{
    Asterisk, DeleteStatement, Expr, ExprTrait, InsertStatement, LockType, Order, Query as Sql, SelectStatement,
    UpdateStatement,
};

use super::filter::Filter;
use super::records::{Query, Sort};
use super::{Model, Values};

/// The models of the query, in its order.
pub(super) fn select<T: Model>(query: &Query) -> SelectStatement {
    let mut statement = filtered::<T>(query);
    let order = if query.sort.descending { Order::Desc } else { Order::Asc };
    statement.column(Asterisk).order_by((T::TABLE, query.sort.column), order);

    // The id orders equal models, so that no page repeats one or skips it.
    if query.sort.column != Sort::BY_ID.column {
        statement.order_by((T::TABLE, Sort::BY_ID.column), Order::Asc);
    }

    statement
}

/// The number of models of the query.
pub(super) fn count<T: Model>(query: &Query) -> SelectStatement {
    let mut statement = filtered::<T>(query);
    statement.expr(Expr::col(Asterisk).count());

    statement
}

fn filtered<T: Model>(query: &Query) -> SelectStatement {
    let mut statement = Sql::select();
    statement.from(T::TABLE);

    for Filter { column, comparison, value } in &query.filters {
        // The name of the table comes with it: SQLite reads an unknown name alone in quotes as a text.
        statement.and_where(Expr::col((T::TABLE, *column)).binary(comparison.operator, value.clone()));
    }

    statement
}

/// The model of the id, that no other transaction changes before the end of this one.
pub(super) fn select_to_change<T: Model>(id: i64) -> SelectStatement {
    let mut statement = select_one::<T>(id);
    statement.lock(LockType::Update);

    statement
}

pub(super) fn select_one<T: Model>(id: impl Into<Expr>) -> SelectStatement {
    let mut statement = Sql::select();
    statement.column(Asterisk).from(T::TABLE).and_where(is(id));

    statement
}

pub(super) fn insert<T: Model>(values: Values) -> InsertStatement {
    let (columns, values): (Vec<_>, Vec<_>) = values.into_iter().unzip();
    let mut statement = Sql::insert();
    // It panics on another number of values than columns: each comes with its column.
    statement.into_table(T::TABLE).columns(columns).values_panic(values.into_iter().map(Expr::from));

    statement
}

pub(super) fn update<T: Model>(id: i64, values: Values) -> UpdateStatement {
    let values = values.into_iter().map(|(column, value)| (column, value.into()));
    let mut statement = Sql::update();
    statement.table(T::TABLE).values(values).and_where(is(id));

    statement
}

pub(super) fn delete<T: Model>(id: i64) -> DeleteStatement {
    let mut statement = Sql::delete();
    statement.from_table(T::TABLE).and_where(is(id));

    statement
}

fn is(id: impl Into<Expr>) -> Expr {
    Expr::col(Sort::BY_ID.column).eq(id)
}
