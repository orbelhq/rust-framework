use std::fmt;

use sea_query::{Expr, ExprTrait, Value};

use super::records::{Query, Records, Result, Sort, records};
use super::{Model, Storage};
use crate::page::{Page, Paging};

/// The models that [`Table::select`](super::Table::select) picks: those that every filter keeps, by id unless they are
/// sorted.
///
/// ```
/// use orbel::{DomainError, Model, Page, Paging, Table};
///
/// async fn list<T: Model>(users: &Table<T>, name: Option<String>) -> Result<Page<T>, DomainError> {
///     users.select().filter("name", name).sort_by(Some("-id")).paginate(Paging::default()).await
/// }
/// ```
#[must_use]
pub struct Selection<T: Model> {
    records: Box<dyn Records<T>>,
    query: Query,
}

impl<T: Model> Selection<T> {
    pub(super) fn new(storage: &Storage) -> Self {
        Self { records: records(storage), query: Query { filters: Vec::new(), sort: Sort::parse("id") } }
    }

    /// Keeps the models whose column equals the value; every one with `None`, such as a filter that the client did not
    /// send.
    pub fn filter(mut self, column: &'static str, value: Option<impl Into<Value>>) -> Self {
        // The name of the table comes with it: SQLite reads an unknown name alone in quotes as a text.
        self.query.filters.extend(value.map(|value| Expr::col((T::TABLE, column)).eq(value.into())));
        self
    }

    /// Sorts by a column, `"-name"` for descending, then by id. `None` changes nothing: the type of the input names the
    /// columns that a client can ask for. Each database has its own place
    /// for the missing values, and its own order of the texts.
    pub fn sort_by(mut self, column: Option<&str>) -> Self {
        self.query.sort = column.map_or(self.query.sort, Sort::parse);
        self
    }

    /// One page of the models, and the size of the whole list, which a database counts at each page.
    ///
    /// # Errors
    ///
    /// When the table has no such column to filter or to sort by, or cannot be read.
    pub async fn paginate(self, paging: Paging) -> Result<Page<T>> {
        self.records.page(self.query, paging).await
    }

    /// The first of the models, such as the user of an email.
    ///
    /// # Errors
    ///
    /// When the table has no such column to filter or to sort by, or cannot be read.
    pub async fn first(self) -> Result<Option<T>> {
        self.records.first(self.query).await
    }
}

impl<T: Model> fmt::Debug for Selection<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Selection").field("query", &self.query).finish_non_exhaustive()
    }
}
