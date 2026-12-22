use std::fmt;
use std::ops::RangeBounds;

use sea_query::Value;

use super::Model;
use super::filter::{Comparison, Filter, within};
use super::records::{Query, Records, Result, Sort};
use crate::page::{Page, Paging};

/// The models that [`Table::select`](super::Table::select) picks: those that every filter keeps, by id unless they are
/// sorted.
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
        let equal = |value: _| Filter { column, comparison: Comparison::EQUAL, value };
        self.query.filters.extend(value.map(Into::into).map(equal));
        self
    }

    /// Keeps the models whose column is in the range, and has a value. Each database has its own order of the
    /// texts. An end that the client did not send is
    /// [`Unbounded`](std::ops::Bound::Unbounded):
    ///
    /// ```
    /// use std::ops::Bound::{Excluded, Unbounded};
    ///
    /// use orbel::{Model, StorageError, Table};
    ///
    /// /// The next models after the last one that the client has, however long the list is.
    /// async fn next<T: Model>(users: &Table<T>, last: Option<i64>) -> Result<Vec<T>, StorageError> {
    ///     users.select().filter_range("id", (last.map_or(Unbounded, Excluded), Unbounded)).take(20).await
    /// }
    ///
    /// async fn adults<T: Model>(users: &Table<T>) -> Result<u64, StorageError> {
    ///     users.select().filter_range("age", 18..).count().await
    /// }
    /// ```
    pub fn filter_range<V: Clone + Into<Value>>(mut self, column: &'static str, range: impl RangeBounds<V>) -> Self {
        self.query.filters.extend(within(column, &range));
        self
    }

    /// Sorts by a column, `"-name"` for descending, then by id. `None` changes nothing. Each database has its own place
    /// for the missing values, and its own order of the texts.
    pub fn sort_by(mut self, column: Option<&'static str>) -> Self {
        self.query.sort = column.map_or(self.query.sort, Sort::parse);
        self
    }

    /// One page of the models, and the size of the whole list, which a database counts at each page. For a list that
    /// grows without end, prefer [`take`](Self::take).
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
        Ok(self.take(1).await?.pop())
    }

    /// The first `limit` models, without counting the others.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn take(self, limit: u32) -> Result<Vec<T>> {
        self.records.take(self.query, limit).await
    }

    /// The number of the models.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn count(self) -> Result<u64> {
        self.records.count(self.query).await
    }
}

impl<T> fmt::Debug for Selection<'_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Selection").field("query", &self.query).finish_non_exhaustive()
    }
}
