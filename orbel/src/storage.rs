//! The tables of the application. The storage keeps them; the models and the queries do not know how.

mod dates;
mod engine;
mod error;
mod filter;
mod json;
mod records;
mod rows;
mod selection;
mod sql;
mod statements;
mod table;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sea_query::Value;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::FromRow;
use sqlx::mysql::MySqlRow;
use sqlx::postgres::PgRow;
use sqlx::sqlite::SqliteRow;
use tokio::task::spawn_blocking;

use crate::config::{Config, StorageDriver};
use crate::database::{Database, unknown_address};
use crate::file::try_write;

pub use error::StorageError;
pub use selection::Selection;
pub use table::Table;

/// The values of the columns of a model, by name.
pub type Values = Vec<(&'static str, Value)>;

/// A type that a [`Table`] keeps, in a JSON file with serde or in a database with [`FromRow`]: derive the three.
///
/// ```
/// use orbel::{Model, Values};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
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
pub trait Model:
    Clone
    + Serialize
    + DeserializeOwned
    + for<'row> FromRow<'row, SqliteRow>
    + for<'row> FromRow<'row, PgRow>
    + for<'row> FromRow<'row, MySqlRow>
    + Send
    + Sync
    + Unpin
    + 'static
{
    /// The name of its table, such as `users`.
    const TABLE: &'static str;

    /// The columns whose value no two models share, such as `email`: a JSON table refuses the second one with a
    /// conflict, a `409`. In a database, a `UNIQUE` constraint of its migration does it. The missing values do not
    /// count.
    const UNIQUE: &'static [&'static str] = &[];

    /// Its id, which the table alone gives.
    fn id_mut(&mut self) -> &mut i64;

    /// The value of each column, but the id: a [`Selection`] filters and sorts by them.
    fn values(&self) -> Values;
}

/// Where the tables are. The same [`Table`] reads and writes them in both.
#[derive(Debug, Clone)]
pub enum Storage {
    /// A JSON file for each, in one folder, enough to prototype without a database.
    ///
    /// Each call reads the file of its table whole, O(n) in the number of models, and a [`Table`] reads it for one call
    /// at a time. The file of a table holds 8 MiB at most: a change beyond answers `507`. Every process of the API
    /// shares the tables, on one computer.
    Json(Arc<Path>),
    /// The tables of a database, that its migrations create with a key `id` that it increments.
    Database(Database),
}

impl Storage {
    /// The storage that `STORAGE_DRIVER` chooses: the folder of `STORAGE_PATH`, or the database of `DATABASE_URL`.
    ///
    /// # Errors
    ///
    /// When no file can be created in `STORAGE_PATH`, `DATABASE_URL` names no known database, or this one does not
    /// answer.
    pub async fn open(config: &Config) -> Result<Self, StorageError> {
        match config.storage_driver {
            StorageDriver::Json => {
                try_folder(config.storage_path.as_path().into()).await?;

                Ok(Self::json(&config.storage_path))
            }
            StorageDriver::Database => {
                let address = config.database_url.as_ref().ok_or_else(unknown_address)?;

                Ok(Self::Database(Database::connect(address).await?))
            }
        }
    }

    /// The tables of this folder, which the first change or [`Self::ping`] creates.
    #[must_use]
    pub fn json(folder: impl Into<PathBuf>) -> Self {
        Self::Json(folder.into().into())
    }

    /// Tells whether the tables can answer now: when a file can be created in the folder of the JSON files, which it
    /// makes when it is missing, or when the database answers.
    ///
    /// # Errors
    ///
    /// When no file can be created in the folder, or the database does not answer. A disk without room is not seen: a
    /// change then answers `507`.
    pub async fn ping(&self) -> Result<(), StorageError> {
        match self {
            Self::Json(folder) => try_folder(Arc::clone(folder)).await,
            Self::Database(database) => database.ping().await,
        }
    }
}

async fn try_folder(folder: Arc<Path>) -> Result<(), StorageError> {
    Ok(spawn_blocking(move || try_write(&folder)).await.map_err(io::Error::from)??)
}
