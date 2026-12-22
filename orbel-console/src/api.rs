use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::document::{Collection, collections, resource};
use crate::output::{Failure, Output};
use crate::resource::create;

/// What became of the collections of a document, by their path.
#[derive(Default)]
struct Made {
    created: Vec<String>,
    /// Those whose domain exists, left as they are.
    skipped: Vec<String>,
    /// Those that no code can hold, and why.
    refused: Vec<(String, String)>,
}

/// Writes the domain of each collection of an `OpenAPI` document that the project does not have yet.
pub(crate) fn make(document: &Path, folder: &Path) -> Result<Output, Failure> {
    let written = fs::read_to_string(document);
    let written = written.map_err(|error| Failure::new(format!("{}: {error}.", document.display())))?;
    let document: Value = serde_json::from_str(&written)?;

    if document.get("paths").is_none() {
        return Err(Failure::new("This is no OpenAPI document: it has no `paths`."));
    }

    let made = collections(&document)
        .iter()
        .fold(Made::default(), |made, collection| made.with(collection, domain(&document, collection, folder)));

    Ok(made.report())
}

/// Whether the domain was written: it is not when it exists.
fn domain(document: &Value, of: &Collection<'_>, folder: &Path) -> Result<bool, String> {
    let resource = resource(document, of, folder)?;

    if folder.join(format!("src/{}.rs", resource.names.module)).exists() {
        return Ok(false);
    }

    create(&resource).map(|_| true).map_err(|failure| failure.to_string())
}

impl Made {
    fn with(mut self, collection: &Collection<'_>, result: Result<bool, String>) -> Self {
        let path = collection.written.to_owned();

        match result {
            Ok(true) => self.created.push(path),
            Ok(false) => self.skipped.push(path),
            Err(reason) => self.refused.push((path, reason)),
        }

        self
    }

    fn report(self) -> Output {
        let created = if self.created.is_empty() { String::from("nothing") } else { self.created.join(", ") };
        let skipped = self.skipped.iter().map(|path| format!("\nAlready there: {path}"));
        let refused = self.refused.iter().map(|(path, reason)| format!("\nNot created: {path}, {reason}"));
        let text = format!("Created: {created}") + &skipped.chain(refused).collect::<String>();
        let refused: Vec<Value> =
            self.refused.iter().map(|(path, reason)| json!({ "path": path, "reason": reason })).collect();

        Output { json: json!({ "created": self.created, "skipped": self.skipped, "refused": refused }), text }
    }
}
