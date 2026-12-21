use std::borrow::Cow;
use std::cmp::Ordering;
use std::result;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::error::StorageError;
use super::rows::Record;
use super::table::{Table, model};
use crate::page::{Page, Paging};

type Result<T> = result::Result<T, StorageError>;

/// The models that [`Table::select`] picks: those whose fields equal every filter, by id unless they are sorted.
///
/// ```
/// use orbel::{Config, Page, Paging, Storage, StorageError, Table};
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// struct User {
///     id: i64,
///     name: String,
/// }
///
/// async fn list(users: &Table<User>, name: Option<&str>) -> Result<Page<User>, StorageError> {
///     users.select().filter("name", name).sort_by(Some("-id")).paginate(Paging::default()).await
/// }
/// # let users = Table::<User>::new(&Storage::new(&Config::default()));
/// # drop(list(&users, None));
/// ```
#[derive(Debug)]
#[must_use]
pub struct Selection<'table, T> {
    table: &'table Table<T>,
    filters: Vec<(&'static str, Value)>,
    sort: &'static str,
}

impl<'table, T> Selection<'table, T> {
    pub(super) const fn new(table: &'table Table<T>) -> Self {
        Self { table, filters: Vec::new(), sort: "id" }
    }

    /// Keeps the models whose field equals the value; every one with `None`, such as a filter that the client did not
    /// send.
    pub fn filter(mut self, field: &'static str, value: Option<impl Into<Value>>) -> Self {
        self.filters.extend(value.map(|value| (field, value.into())));
        self
    }

    /// Sorts by a field, `"-name"` for descending, then by id: a text, or a [`Choice`](crate::Choice) of the client.
    /// `None` changes nothing.
    pub fn sort_by(mut self, field: Option<impl Into<&'static str>>) -> Self {
        self.sort = field.map_or(self.sort, Into::into);
        self
    }
}

impl<T: DeserializeOwned + Send + 'static> Selection<'_, T> {
    /// One page of the models. The table is read whole: O(n log n) in the number of its models.
    ///
    /// # Errors
    ///
    /// When the model has no such field to filter or to sort by, or the table cannot be read.
    pub async fn paginate(self, paging: Paging) -> Result<Page<T>> {
        let page = Page::cut(self.rows().await?, paging);

        page.try_map(|(id, row)| model(id, row))
    }

    /// The first of the models, such as the user of an email.
    ///
    /// # Errors
    ///
    /// When the model has no such field to filter or to sort by, or the table cannot be read.
    pub async fn first(self) -> Result<Option<T>> {
        let first = self.rows().await?.into_iter().next();

        first.map(|(id, row)| model(id, row)).transpose()
    }

    /// The rows that are selected, in order.
    async fn rows(self) -> Result<Vec<(i64, Record)>> {
        self.table.known(self.sort.trim_start_matches('-'))?;
        self.filters.iter().try_for_each(|(field, _)| self.table.known(field))?;
        let rows = self.table.rows().await?.into_iter().filter_map(|(id, row)| Some((id, row?)));
        let mut selected: Vec<_> = rows.filter(|(_, row)| self.keeps(row)).collect();

        // The rows come by id, and a stable sort keeps this order between equal ones.
        selected.sort_by(|one, other| self.compare(one, other));
        Ok(selected)
    }

    fn compare(&self, (first, one): &(i64, Record), (second, other): &(i64, Record)) -> Ordering {
        let descending = self.sort.strip_prefix('-');
        let field = descending.unwrap_or(self.sort);
        let order = if field == "id" { first.cmp(second) } else { compare(one.get(field), other.get(field)) };

        if descending.is_some() { order.reverse() } else { order }
    }

    fn keeps(&self, row: &Record) -> bool {
        self.filters.iter().all(|(field, value)| row.get(*field).unwrap_or(&Value::Null) == value)
    }
}

/// Orders a missing value first, then numbers by value and texts by their characters.
fn compare(one: Option<&Value>, other: Option<&Value>) -> Ordering {
    let (one, other) = (one.unwrap_or(&Value::Null), other.unwrap_or(&Value::Null));
    let known = other.is_null().cmp(&one.is_null());
    let order = compare_numbers(one, other).unwrap_or_else(|| text(one).cmp(&text(other)));

    known.then(order)
}

/// `None` when one of them is not a number.
fn compare_numbers(one: &Value, other: &Value) -> Option<Ordering> {
    let whole = one.as_i64().zip(other.as_i64()).map(|(one, other)| one.cmp(&other));

    whole.or_else(|| one.as_f64()?.partial_cmp(&other.as_f64()?))
}

/// A value that is not a text by its JSON, so that `false` comes before `true`.
fn text(value: &Value) -> Cow<'_, str> {
    value.as_str().map_or_else(|| value.to_string().into(), Cow::from)
}
