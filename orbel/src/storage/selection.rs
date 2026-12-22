use std::fmt;

use sea_query::Value;

use super::Model;
use super::records::{Query, Records, Result, Sort};
use crate::page::{Page, Paging};

/// The models that [`Table::select`](super::Table::select) picks: those whose columns equal every filter, by id
/// unless they are sorted.
///
/// ```
/// use orbel::{Model, Page, Paging, StorageError, Table};
///
/// async fn list<T: Model>(users: &Table<T>, name: Option<String>) -> Result<Page<T>, StorageError> {
///     users.select().filter("name", name).sort_by(Some("-id")).paginate(Paging::default()).await
/// }
/// ```
#[must_use]
pub struct Selection<'table, T> {
    records: &'table dyn Records<T>,
    query: Query,
}

impl<'table, T: Model> Selection<'table, T> {
    pub(super) const fn new(records: &'table dyn Records<T>) -> Self {
        Self { records, query: Query { filters: Vec::new(), sort: Sort::BY_ID } }
    }

    /// Keeps the models whose column equals the value; every one with `None`, such as a filter that the client did not
    /// send.
    pub fn filter(mut self, column: &'static str, value: Option<impl Into<Value>>) -> Self {
        self.query.filters.extend(value.map(|value| (column, value.into())));
        self
    }

    /// Sorts by a column, `"-name"` for descending, then by id. `None` changes nothing. Each database has its own place
    /// for the missing values, and its own order of the texts.
    pub fn sort_by(mut self, column: Option<&'static str>) -> Self {
        self.query.sort = column.map_or(self.query.sort, Sort::parse);
        self
    }

    /// One page of the models.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn paginate(self, paging: Paging) -> Result<Page<T>> {
        self.records.page(self.query, paging).await
    }

    /// The first of the models, such as the user of an email.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn first(self) -> Result<Option<T>> {
        self.records.first(self.query).await
    }
}

impl<T> fmt::Debug for Selection<'_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Selection").field("query", &self.query).finish_non_exhaustive()
    }
}
