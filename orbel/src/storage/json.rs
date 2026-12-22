//! The tables in JSON files, whose queries run in memory.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use futures_util::FutureExt;
use sea_query::{Value, sea_value_to_json_value};
use serde_json::Value as Json;

use super::records::{Answer, Change, Query, Records, Result, Sort};
use super::rows::{change, insert, read};
use super::{Model, StorageError};
use crate::page::{Page, Paging};

/// The table of a model in this folder.
pub(super) struct JsonTable(pub(super) Arc<Path>);

/// A model with its columns as JSON, the id included.
struct Row<T> {
    columns: HashMap<&'static str, Json>,
    model: T,
}

impl JsonTable {
    /// The models of the query, in order: O(n log n) in the number of models of the table.
    async fn select<T: Model>(&self, query: Query) -> Result<Vec<T>> {
        let rows: Vec<Row<T>> = read(&self.0).await?.into_values().flatten().map(Row::new).collect();
        check(rows.first(), &query)?;
        let filters: Vec<(&str, Json)> = query.filters.iter().map(|(name, value)| (*name, json(value))).collect();
        let mut selected: Vec<Row<T>> = rows.into_iter().filter(|row| row.equals(&filters)).collect();

        // The rows come by id, and a stable sort keeps this order between equal ones.
        selected.sort_by(|one, other| one.compare(other, query.sort));
        Ok(selected.into_iter().map(|row| row.model).collect())
    }

    async fn change<T: Model>(&self, id: i64, update: Change<T>) -> Result<Option<T>> {
        let changed = change(&self.0, move |rows| {
            let model = rows.get_mut(&id)?.as_mut()?;
            update(model);
            *model.id_mut() = id;

            Some(model.clone())
        });

        Ok(changed.await?)
    }
}

impl<T: Model> Records<T> for JsonTable {
    fn page(&self, query: Query, paging: Paging) -> Answer<'_, Page<T>> {
        self.select(query).map(move |models| Ok(Page::cut(models?, paging))).boxed()
    }

    fn first(&self, query: Query) -> Answer<'_, Option<T>> {
        self.select(query).map(|models| Ok(models?.into_iter().next())).boxed()
    }

    fn create(&self, model: T) -> Answer<'_, T> {
        change(&self.0, |rows| insert(rows, model)).map(|created| Ok(created?)).boxed()
    }

    fn update(&self, id: i64, update: Change<T>) -> Answer<'_, Option<T>> {
        self.change(id, update).boxed()
    }

    fn delete(&self, id: i64) -> Answer<'_, bool> {
        let deleted = change::<T, _>(&self.0, move |rows| rows.get_mut(&id).and_then(Option::take).is_some());

        deleted.map(|deleted| Ok(deleted?)).boxed()
    }
}

/// Refuses a column that the model does not have.
fn check<T: Model>(row: Option<&Row<T>>, query: &Query) -> Result<()> {
    let asked = query.filters.iter().map(|(column, _)| *column).chain([query.sort.column]);
    let unknown = row.and_then(|row| row.lacks(asked));

    unknown.map_or(Ok(()), |column| Err(StorageError::UnknownColumn { table: T::TABLE, column }))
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

    fn compare(&self, other: &Self, sort: Sort) -> Ordering {
        let order = compare(self.columns.get(sort.column), other.columns.get(sort.column));

        if sort.descending { order.reverse() } else { order }
    }
}

/// The JSON of a value, so that numbers of two Rust types compare by their value.
fn json(value: &Value) -> Json {
    sea_value_to_json_value(value)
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
