use std::collections::HashMap;

use futures_util::future::BoxFuture;
use sea_query::Expr;

use super::connection::Link;
use super::sql::SqlTable;
use super::{Model, Storage};
use crate::domain::StoreError;
use crate::page::{Page, Paging};

pub(super) type Result<T> = std::result::Result<T, StoreError>;
pub(super) type Answer<'call, T> = BoxFuture<'call, Result<T>>;
/// Changes a stored model, and tells whether to write it: nothing is written otherwise.
pub(super) type Change<'call, T> = Box<dyn FnOnce(&mut T) -> bool + Send + 'call>;

/// What the databases, each with its own type of connection, do for the models of one table.
pub(super) trait Records<T: Model>: Send + Sync {
    fn page(&self, query: Query, paging: Paging) -> Answer<'_, Page<T>>;
    fn first(&self, query: Query) -> Answer<'_, Option<T>>;
    fn find(&self, ids: Vec<T::Id>) -> Answer<'_, HashMap<T::Id, T>>;
    fn create(&self, model: T) -> Answer<'_, T>;
    /// Gives the model back as it is stored, or as `change` left it when it is not to be written.
    fn change<'call>(&'call self, id: T::Id, change: Change<'call, T>) -> Answer<'call, T>;
    fn delete<'call>(&'call self, id: T::Id, allow: Change<'call, T>) -> Answer<'call, ()>;
}

/// The models to read: those that every filter keeps, in the order of a column.
#[derive(Debug)]
pub(super) struct Query {
    pub(super) filters: Vec<Expr>,
    pub(super) sort: Sort,
}

#[derive(Debug)]
pub(super) struct Sort {
    pub(super) column: String,
    pub(super) descending: bool,
}

impl Sort {
    /// `"name"`, or `"-name"` for descending.
    pub(super) fn parse(text: &str) -> Self {
        let descending = text.strip_prefix('-');

        Self { column: descending.unwrap_or(text).to_owned(), descending: descending.is_some() }
    }
}

/// The refusal of an id that the table does not have.
pub(super) fn missing<T: Model>(id: &T::Id) -> StoreError {
    StoreError::NotFound { resource: T::resource(), id: id.to_string() }
}

/// The table of the model in this storage.
pub(super) fn records<T: Model>(storage: &Storage) -> Box<dyn Records<T>> {
    match storage.link() {
        #[cfg(feature = "sqlite")]
        Link::Sqlite(source) => Box::new(SqlTable(source)),
        #[cfg(feature = "postgres")]
        Link::Postgres(source) => Box::new(SqlTable(source)),
        #[cfg(feature = "mysql")]
        Link::MySql(source) => Box::new(SqlTable(source)),
    }
}
