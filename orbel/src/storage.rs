//! The tables of the application. The storage keeps them; the models and the queries do not know how.

mod error;
mod rows;
mod selection;
mod table;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sea_query::Value;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use error::StorageError;
pub use selection::Selection;
pub use table::Table;

/// The values of the columns of a model, by name.
pub type Values = Vec<(&'static str, Value)>;

/// A type that a [`Table`] keeps.
///
/// ```
/// use orbel::{Model, Values};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Debug, Clone, Serialize, Deserialize)]
/// struct User {
///     id: i64,
///     email: String,
/// }
///
/// impl Model for User {
///     const TABLE: &'static str = "users";
///
///     fn id_mut(&mut self) -> &mut i64 {
///         &mut self.id
///     }
///
///     fn values(&self) -> Values {
///         vec![("email", self.email.clone().into())]
///     }
/// }
/// ```
pub trait Model: Clone + Serialize + DeserializeOwned + Send + Sync + 'static {
    /// The name of its table, such as `users`.
    const TABLE: &'static str;

    /// Its id, which the table alone gives.
    fn id_mut(&mut self) -> &mut i64;

    /// The value of each column, but the id: a [`Selection`] filters and sorts by them.
    fn values(&self) -> Values;
}

/// Where the tables are: a JSON file for each, in one folder, enough to prototype without a database.
///
/// Each call reads the file of its table whole, O(n) in the number of models. Every process of the API shares the
/// tables, on one computer.
#[derive(Debug, Clone)]
pub struct Storage(Arc<Path>);

impl Storage {
    /// The tables of this folder, that of `STORAGE_PATH`, which is created at the first change.
    #[must_use]
    pub fn json(folder: impl Into<PathBuf>) -> Self {
        Self(folder.into().into())
    }
}
