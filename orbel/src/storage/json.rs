//! The tables in JSON files, whose queries run in memory.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use futures_util::FutureExt;
use sea_query::{Value, sea_value_to_json_value};
use serde_json::Value as Json;
use tokio::sync::Mutex;

use super::dates::sortable;
use super::filter::Filter;
use super::folder::{Files, JsonFolder, Staged, blocking};
use super::records::{Answer, Change, Check, Query, Records, Result, Sort};
use super::rows;
use super::transaction::{Held, Slot};
use super::{Model, StorageError};
use crate::page::{Page, Paging};

/// The table of a model in JSON files.
pub(super) enum JsonTable {
    Folder {
        folder: JsonFolder,
        /// Held during a read, so that many at once do not each keep the whole table in memory.
        reading: Arc<Mutex<()>>,
    },
    Transaction(Weak<Slot<Staged>>),
}

/// A model with its columns as JSON, the id included.
struct Row<T> {
    columns: HashMap<&'static str, Json>,
    model: T,
}

impl JsonTable {
    pub(super) fn new(folder: &JsonFolder) -> Self {
        Self::Folder { folder: folder.clone(), reading: Arc::default() }
    }

    pub(super) fn within(slot: &Arc<Slot<Staged>>) -> Self {
        Self::Transaction(Arc::downgrade(slot))
    }

    /// What `keep` keeps of the models of the query.
    async fn select<T: Model, R: Send + 'static>(
        &self,
        query: Query,
        keep: impl FnOnce(Vec<T>) -> R + Send + 'static,
    ) -> Result<R> {
        self.read(move |files| select(files, &query).map(keep)).await
    }

    async fn read<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut dyn Files) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        match self {
            Self::Folder { folder, reading } => folder.read(reading, work).await,
            Self::Transaction(slot) => within(slot, work).await,
        }
    }

    async fn change<R: Send + 'static>(
        &self,
        table: &'static str,
        work: impl FnOnce(&mut dyn Files) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        match self {
            Self::Folder { folder, .. } => folder.change(table, work).await,
            Self::Transaction(slot) => within(slot, work).await,
        }
    }
}

/// Does the work on the files of a transaction, which it ends when it fails.
async fn within<R: Send + 'static>(
    slot: &Weak<Slot<Staged>>,
    work: impl FnOnce(&mut dyn Files) -> Result<R> + Send + 'static,
) -> Result<R> {
    let mut held = Held::take(slot).await?;
    let done = move || Ok((work(&mut held.state)?, held));
    let (answer, held) = blocking(done).await?;
    // Not before: a client that left meanwhile has ended the transaction.
    held.keep();

    Ok(answer)
}

/// The models of the query, in order: O(n log n) in the number of models of the table.
fn select<T: Model>(files: &dyn Files, query: &Query) -> Result<Vec<T>> {
    let rows: Vec<Row<T>> = rows::read(files)?.into_values().flatten().map(Row::new).collect();
    check(rows.first(), query)?;
    let filters: Vec<(&Filter, Json)> =
        query.filters.iter().map(|filter| (filter, json(filter.value.clone()))).collect();
    let mut selected: Vec<Row<T>> = rows.into_iter().filter(|row| row.passes(&filters)).collect();

    // The rows come by id, and a stable sort keeps this order between equal ones.
    selected.sort_by(|one, other| one.compare(other, query.sort));
    Ok(selected.into_iter().map(|row| row.model).collect())
}

impl<T: Model> Records<T> for JsonTable {
    fn page(&self, query: Query, paging: Paging) -> Answer<'_, Page<T>> {
        self.select(query, move |models| Page::cut(models, paging)).boxed()
    }

    fn take(&self, query: Query, limit: u32) -> Answer<'_, Vec<T>> {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);

        self.select(query, move |models: Vec<T>| models.into_iter().take(limit).collect()).boxed()
    }

    fn count(&self, query: Query) -> Answer<'_, u64> {
        self.select(query, |models: Vec<T>| u64::try_from(models.len()).unwrap_or(u64::MAX)).boxed()
    }

    fn create(&self, model: T) -> Answer<'_, T> {
        self.change(T::TABLE, |files| rows::insert(files, model)).boxed()
    }

    fn update(&self, id: i64, allow: Check<T>, update: Change<T>) -> Answer<'_, Option<T>> {
        self.change(T::TABLE, move |files| rows::change(files, id, allow, update)).boxed()
    }

    fn delete(&self, id: i64, allow: Check<T>) -> Answer<'_, bool> {
        self.change(T::TABLE, move |files| rows::remove(files, id, allow)).boxed()
    }
}

/// Refuses a column that the model does not have.
fn check<T: Model>(row: Option<&Row<T>>, query: &Query) -> Result<()> {
    let asked = query.filters.iter().map(|filter| filter.column).chain([query.sort.column]);
    let unknown = row.and_then(|row| row.lacks(asked));

    unknown.map_or(Ok(()), |column| Err(StorageError::UnknownColumn { table: T::TABLE, column }))
}

impl<T: Model> Row<T> {
    fn new(mut model: T) -> Self {
        let id = ("id", Json::from(*model.id_mut()));
        let values = model.values().into_iter().map(|(column, value)| (column, json(value)));

        Self { columns: values.chain([id]).collect(), model }
    }

    /// The first of the columns that the model does not have.
    fn lacks(&self, mut columns: impl Iterator<Item = &'static str>) -> Option<&'static str> {
        columns.find(|column| !self.columns.contains_key(column))
    }

    /// Tells whether every filter, with its value in JSON, keeps the model.
    fn passes(&self, filters: &[(&Filter, Json)]) -> bool {
        filters.iter().all(|(filter, value)| {
            let stored = self.columns.get(filter.column);
            let known = ![stored, Some(value)].contains(&Some(&Json::Null));

            known && filter.comparison.accepted.contains(&compare(stored, Some(value)))
        })
    }

    fn compare(&self, other: &Self, sort: Sort) -> Ordering {
        let order = compare(self.columns.get(sort.column), other.columns.get(sort.column));

        if sort.descending { order.reverse() } else { order }
    }
}

/// The JSON of a value, so that numbers of two Rust types compare by their value.
pub(super) fn json(value: Value) -> Json {
    sea_value_to_json_value(&sortable(value))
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
