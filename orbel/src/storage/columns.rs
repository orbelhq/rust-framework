use std::io;

use serde_json::{Map, Value as Json};

use super::records::Result;
use super::{Model, StorageError, Values};

/// The values of the model to write, unless they forget a field that serde writes: a JSON file would keep it, and a
/// database would lose it without an error.
pub(super) fn columns<T: Model>(model: &T) -> Result<Values> {
    let fields: Map<String, Json> =
        serde_json::to_value(model).and_then(serde_json::from_value).map_err(io::Error::from)?;
    let values = model.values();
    let columns: Vec<&str> = values.iter().map(|(column, _)| *column).chain(["id"]).collect();

    match fields.into_iter().find(|(name, _)| !columns.contains(&name.as_str())) {
        Some((column, _)) => Err(StorageError::MissingColumn { table: T::TABLE, column }),
        None => Ok(values),
    }
}
