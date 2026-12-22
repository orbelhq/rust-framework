use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::result;

use sea_query::{Value, sea_value_to_json_value};
use serde_json::Value as Json;

use super::error::StorageError;
use super::rows::read;
use super::{Model, Storage};
use crate::page::{Page, Paging};

type Result<T> = result::Result<T, StorageError>;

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
#[derive(Debug)]
#[must_use]
pub struct Selection<'table, T> {
    storage: &'table Storage,
    filters: Vec<(&'static str, Value)>,
    sort: &'static str,
    model: PhantomData<fn() -> T>,
}

/// A model with its columns as JSON, the id included.
struct Row<T> {
    columns: HashMap<&'static str, Json>,
    model: T,
}

impl<'table, T: Model> Selection<'table, T> {
    pub(super) const fn new(storage: &'table Storage) -> Self {
        Self { storage, filters: Vec::new(), sort: "id", model: PhantomData }
    }

    /// Keeps the models whose column equals the value; every one with `None`, such as a filter that the client did not
    /// send.
    pub fn filter(mut self, column: &'static str, value: Option<impl Into<Value>>) -> Self {
        self.filters.extend(value.map(|value| (column, value.into())));
        self
    }

    /// Sorts by a column, `"-name"` for descending, then by id. `None` changes nothing.
    pub fn sort_by(mut self, column: Option<&'static str>) -> Self {
        self.sort = column.unwrap_or(self.sort);
        self
    }

    /// One page of the models.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn paginate(self, paging: Paging) -> Result<Page<T>> {
        Ok(Page::cut(self.models().await?, paging))
    }

    /// The first of the models, such as the user of an email.
    ///
    /// # Errors
    ///
    /// When the model has no such column to filter or to sort by, or the table cannot be read.
    pub async fn first(self) -> Result<Option<T>> {
        Ok(self.models().await?.into_iter().next())
    }

    /// The models that are selected, in order: O(n log n) in the number of models of the table.
    async fn models(self) -> Result<Vec<T>> {
        let rows: Vec<Row<T>> = read(&self.storage.0).await?.into_values().flatten().map(Row::new).collect();
        self.check(rows.first())?;
        let filters: Vec<(&str, Json)> = self.filters.iter().map(|(name, value)| (*name, json(value))).collect();
        let mut selected: Vec<Row<T>> = rows.into_iter().filter(|row| row.equals(&filters)).collect();

        // The rows come by id, and a stable sort keeps this order between equal ones.
        selected.sort_by(|one, other| compare_by(self.sort, &one.columns, &other.columns));
        Ok(selected.into_iter().map(|row| row.model).collect())
    }

    /// Refuses a column that the model does not have.
    fn check(&self, row: Option<&Row<T>>) -> Result<()> {
        let sort = self.sort.strip_prefix('-').unwrap_or(self.sort);
        let asked = self.filters.iter().map(|(column, _)| *column).chain([sort]);
        let unknown = row.and_then(|row| row.lacks(asked));

        unknown.map_or(Ok(()), |column| Err(StorageError::UnknownColumn { table: T::TABLE, column }))
    }
}

impl<T: Model> Row<T> {
    fn new(mut model: T) -> Self {
        let id = ("id", Json::from(*model.id_mut()));
        let values = model.values().into_iter().map(|(column, value)| (column, json(&value)));

        Self { columns: values.chain([id]).collect(), model }
    }

    /// The first of the columns that the model does not have.
    fn lacks(&self, mut columns: impl Iterator<Item = &'static str>) -> Option<&'static str> {
        columns.find(|column| !self.columns.contains_key(column))
    }

    fn equals(&self, filters: &[(&str, Json)]) -> bool {
        filters.iter().all(|(column, value)| self.columns.get(column) == Some(value))
    }
}

/// The JSON of a value, so that numbers of two Rust types compare by their value.
fn json(value: &Value) -> Json {
    sea_value_to_json_value(value)
}

/// Orders two rows by `name`, or by `-name` for descending.
fn compare_by(sort: &str, one: &HashMap<&str, Json>, other: &HashMap<&str, Json>) -> Ordering {
    let descending = sort.strip_prefix('-');
    let column = descending.unwrap_or(sort);
    let order = compare(one.get(column), other.get(column));

    if descending.is_some() { order.reverse() } else { order }
}

/// Orders a missing value first, then numbers by value and texts by their characters.
fn compare(one: Option<&Json>, other: Option<&Json>) -> Ordering {
    let (one, other) = (one.unwrap_or(&Json::Null), other.unwrap_or(&Json::Null));
    let known = other.is_null().cmp(&one.is_null());
    let order = compare_numbers(one, other).unwrap_or_else(|| text(one).cmp(&text(other)));

    known.then(order)
}

/// `None` when one of them is not a number.
fn compare_numbers(one: &Json, other: &Json) -> Option<Ordering> {
    let whole = one.as_i64().zip(other.as_i64()).map(|(one, other)| one.cmp(&other));

    whole.or_else(|| one.as_f64()?.partial_cmp(&other.as_f64()?))
}

/// A value that is not a text by its JSON, so that `false` comes before `true`.
fn text(value: &Json) -> Cow<'_, str> {
    value.as_str().map_or_else(|| value.to_string().into(), Cow::from)
}
