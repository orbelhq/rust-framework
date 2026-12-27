//! The statements of the tables, which each database writes in its own SQL.

use sea_query::{
    Asterisk, DeleteStatement, Expr, ExprTrait, InsertStatement, LockType, Order, Query as Sql, SelectStatement,
    UpdateStatement, Value,
};

use super::records::Query;
use super::{Id, Model, Values};

/// The key of every table.
pub(super) const ID: &str = "id";

/// The models of the query, in its order.
pub(super) fn select<T: Model>(query: &Query) -> SelectStatement {
    let mut statement = filtered::<T>(query);
    let order = if query.sort.descending { Order::Desc } else { Order::Asc };
    read(&mut statement, T::COLUMNS).order_by((T::TABLE, query.sort.column.clone()), order);

    // The id orders equal models, so that no page repeats one or skips it.
    if query.sort.column != ID {
        statement.order_by((T::TABLE, ID), Order::Asc);
    }

    statement
}

/// The statement, that reads the id and these columns, or every column when there is none.
fn read<'a>(statement: &'a mut SelectStatement, columns: &[&'static str]) -> &'a mut SelectStatement {
    if columns.is_empty() {
        return statement.column(Asterisk);
    }

    statement.column(ID).columns(columns.iter().copied())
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

    for filter in &query.filters {
        statement.and_where(filter.clone());
    }

    statement
}

/// The model of the id, that no other transaction changes before the end of this one.
pub(super) fn select_to_change<T: Model>(id: &T::Id) -> SelectStatement {
    let mut statement = select_one::<T>(value(id));
    statement.lock(LockType::Update);

    statement
}

pub(super) fn select_one<T: Model>(id: Expr) -> SelectStatement {
    let mut statement = Sql::select();
    read(&mut statement, T::COLUMNS).from(T::TABLE).and_where(is(id));

    statement
}

/// The models of the ids that exist.
pub(super) fn select_many<T: Model>(ids: Vec<T::Id>) -> SelectStatement {
    let mut statement = Sql::select();
    read(&mut statement, T::COLUMNS)
        .from(T::TABLE)
        .and_where(Expr::col(ID).is_in(ids.into_iter().map(Into::<Value>::into)));

    statement
}

pub(super) fn insert<T: Model>(values: Values) -> InsertStatement {
    let (columns, values): (Vec<_>, Vec<_>) = values.into_iter().unzip();
    let mut statement = Sql::insert();
    // It panics on another number of values than columns: each comes with its column.
    statement.into_table(T::TABLE).columns(columns).values_panic(values.into_iter().map(Expr::from));

    statement
}

pub(super) fn update<T: Model>(id: &T::Id, values: Values) -> UpdateStatement {
    let values = values.into_iter().map(|(column, value)| (column, value.into()));
    let mut statement = Sql::update();
    statement.table(T::TABLE).values(values).and_where(is(value(id)));

    statement
}

pub(super) fn delete<T: Model>(id: &T::Id) -> DeleteStatement {
    let mut statement = Sql::delete();
    statement.from_table(T::TABLE).and_where(is(value(id)));

    statement
}

/// The id as a value of a statement.
pub(super) fn value(id: &impl Id) -> Expr {
    Expr::val(id.clone())
}

fn is(id: Expr) -> Expr {
    Expr::col(ID).eq(id)
}
