use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::document::{collections, resource};
use crate::output::{Failure, Output};
use crate::project::{Source, format};
use crate::resource::{NEXT, Project, create, is_present};

/// What became of the collections of a document.
#[derive(Default)]
struct Made {
    written: Vec<Source>,
    /// The paths of those whose domain exists, left as they are.
    skipped: Vec<String>,
    /// The paths of those that no code can hold, and why.
    refused: Vec<(String, String)>,
}

/// Writes the domain of each collection of an `OpenAPI` document that the project does not have yet.
///
/// It fails when it refuses one, and tells what it made of the others.
pub(crate) fn make(document: &Path, project: Project<'_>) -> Result<Output, Failure> {
    let text = fs::read_to_string(document);
    let text = text.map_err(|error| Failure::new(format!("{}: {error}.", document.display())))?;
    let document: Value = serde_json::from_str(&text)?;

    if document.get("paths").is_none() {
        return Err(Failure::new("This is no OpenAPI document: it has no `paths`."));
    }

    let made = made(&document, project);
    format(project.0)?;

    made.result()
}

fn made(document: &Value, project: Project<'_>) -> Made {
    let mut made = Made::default();

    for collection in collections(document) {
        match resource(document, &collection)
            .map(|resource| (is_present(&resource, project.0), create(&resource, project)))
        {
            Err(reason) => made.refused.push((collection.written.to_owned(), reason)),
            Ok((true, _)) => made.skipped.push(collection.written.to_owned()),
            Ok((false, Err(failure))) => made.refused.push((collection.written.to_owned(), failure.to_string())),
            Ok((false, Ok(files))) => made.written.extend(files),
        }
    }

    made
}

impl Made {
    fn result(self) -> Result<Output, Failure> {
        let report = self.report();

        if self.refused.is_empty() { Ok(report) } else { Err(report.into()) }
    }

    fn report(&self) -> Output {
        let output = Output::written(&self.written, if self.written.is_empty() { "" } else { NEXT });
        let refused = self.refused.iter().map(|(path, reason)| json!({ "path": path, "reason": reason }));
        let refused: Vec<Value> = refused.collect();
        let output = output.with("skipped", &json!(self.skipped)).with("refused", &json!(refused));
        let skipped = self.skipped.iter().map(|path| format!("Already there: {path}"));
        let reasons = self.refused.iter().map(|(path, reason)| format!("Not written: {path}: {reason}"));

        skipped.chain(reasons).fold(output, Output::and_line)
    }
}
