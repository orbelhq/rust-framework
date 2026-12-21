//! The tables of the application: a JSON file each, enough to prototype without a database.

mod error;
mod rows;
mod selection;
mod shape;
mod table;

use std::path::Path;
use std::sync::Arc;

use crate::config::Config;

pub use error::StorageError;
pub use selection::Selection;
pub use table::Table;

/// Holds the tables of the API: a JSON file for each, in the folder of `STORAGE_PATH`, `storage/data` by default.
///
/// One process at a time may write them: run a single process of the API on JSON tables.
///
/// ```
/// use orbel::{Config, Storage, Table};
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// struct User {
///     id: i64,
///     name: String,
/// }
///
/// let storage = Storage::new(&Config::default());
/// // Its rows are in storage/data/users.json.
/// let users = Table::<User>::new(&storage);
/// ```
#[derive(Debug, Clone)]
pub struct Storage(Arc<Path>);

impl Storage {
    /// The storage of the API that has these settings.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self(config.storage_path.as_path().into())
    }
}
