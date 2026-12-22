use std::result;
use std::sync::Arc;

use futures_util::future::BoxFuture;

use super::connection::Source;
use super::filter::Filter;
use super::json::JsonTable;
use super::sql::SqlTable;
use super::transaction::{DatabaseParts, Parts};
use super::{Model, Storage, StorageError};
use crate::database::Database;
use crate::page::{Page, Paging};

pub(super) type Result<T> = result::Result<T, StorageError>;
pub(super) type Answer<'table, T> = BoxFuture<'table, Result<T>>;
/// Changes a stored model, or refuses to: then it answers `false`, and nothing is written.
pub(super) type Change<T> = Box<dyn FnOnce(&mut T) -> bool + Send>;

/// What a kind of storage does for the models of one table.
pub(super) trait Records<T>: Send + Sync {
    fn page(&self, query: Query, paging: Paging) -> Answer<'_, Page<T>>;
    fn take(&self, query: Query, limit: u32) -> Answer<'_, Vec<T>>;
    fn count(&self, query: Query) -> Answer<'_, u64>;
    fn create(&self, model: T) -> Answer<'_, T>;
    /// A change refused, here as in `delete`, is as a model that does not exist: only the caller knows why.
    fn update(&self, id: i64, change: Change<T>) -> Answer<'_, Option<T>>;
    fn delete(&self, id: i64, allow: Change<T>) -> Answer<'_, bool>;
}

/// The models to read: those that every filter keeps, in the order of a column.
#[derive(Debug)]
pub(super) struct Query {
    pub(super) filters: Vec<Filter>,
    pub(super) sort: Sort,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Sort {
    pub(super) column: &'static str,
    pub(super) descending: bool,
}

impl Sort {
    pub(super) const BY_ID: Self = Self { column: "id", descending: false };

    /// `"name"`, or `"-name"` for descending.
    pub(super) fn parse(text: &'static str) -> Self {
        let descending = text.strip_prefix('-');

        Self { column: descending.unwrap_or(text), descending: descending.is_some() }
    }
}

/// The table of the model in this storage.
pub(super) fn records<T: Model>(storage: &Storage) -> Arc<dyn Records<T>> {
    match storage {
        Storage::Json(folder) => Arc::new(JsonTable::new(folder)),
        Storage::Database(database) => database_records(database),
    }
}

fn database_records<T: Model>(database: &Database) -> Arc<dyn Records<T>> {
    match database {
        Database::Sqlite(pool) => Arc::new(SqlTable(Source::Pool(pool.clone()))),
        Database::Postgres(pool) => Arc::new(SqlTable(Source::Pool(pool.clone()))),
        Database::MySql(pool) => Arc::new(SqlTable(Source::Pool(pool.clone()))),
    }
}

/// The table of the model in this transaction.
pub(super) fn records_within<T: Model>(parts: &Parts) -> Arc<dyn Records<T>> {
    match parts {
        Parts::Json(slot) => Arc::new(JsonTable::within(slot)),
        Parts::Database(parts) => database_records_within(parts),
    }
}

fn database_records_within<T: Model>(parts: &DatabaseParts) -> Arc<dyn Records<T>> {
    match parts {
        DatabaseParts::Sqlite(slot) => Arc::new(SqlTable(Source::Transaction(Arc::downgrade(slot)))),
        DatabaseParts::Postgres(slot) => Arc::new(SqlTable(Source::Transaction(Arc::downgrade(slot)))),
        DatabaseParts::MySql(slot) => Arc::new(SqlTable(Source::Transaction(Arc::downgrade(slot)))),
    }
}
