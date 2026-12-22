use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};

use crate::command::Resource;
use crate::document::{Collection, collections, resource};
use crate::edit;
use crate::operations::{missing, operations, served};
use crate::output::{Failure, Output};
use crate::project::{format, read};
use crate::resource::create;
use crate::version::VERSIONS;

/// What became of the collections of a document, by their path.
#[derive(Default, Serialize)]
struct Made {
    created: Vec<String>,
    /// Those whose domain exists, left as they are.
    skipped: Vec<String>,
    /// Those that no code can hold, and why.
    refused: Vec<Refusal>,
    /// The operations of the document that no domain has: their routes are to write by hand.
    missing: Vec<String>,
    /// The operations of the created domains that the document does not have.
    added: Vec<String>,
    /// Why the command fails, when it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

#[derive(Serialize)]
struct Refusal {
    path: String,
    reason: String,
}

/// Writes the domain of each collection of an `OpenAPI` document that the project does not have yet.
///
/// It fails when it refuses one, and tells what it made of the others.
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
    format(folder)?;

    made.compared(&operations(&document)).result()
}

/// Whether the domain was written: it is not when it exists.
fn domain(document: &Value, of: &Collection<'_>, folder: &Path) -> Result<bool, String> {
    let resource = resource(document, of, folder)?;

    written(&resource).map_err(|failure| failure.to_string())
}

fn written(resource: &Resource) -> Result<bool, Failure> {
    if resource.folder.join(format!("src/{}.rs", resource.names.module)).exists() {
        return kept(resource);
    }

    create(resource).map(|_| true)
}

/// Leaves a domain that exists, and refuses one that the version of the document does not serve.
fn kept(Resource { names, version, folder, .. }: &Resource) -> Result<bool, Failure> {
    let routes = format!("crate::{}::routes", names.module);
    let code = read(folder, VERSIONS)?;
    let (_, list) = edit::version(&code, *version)?;

    if list.contains(&routes) {
        Ok(false)
    } else {
        Err(Failure::new(format!("the domain exists: add {routes} to `V{version}` in {VERSIONS}")))
    }
}

impl Made {
    fn with(mut self, collection: &Collection<'_>, result: Result<bool, String>) -> Self {
        let path = collection.written.to_owned();

        match result {
            Ok(true) => self.created.push(path),
            Ok(false) => self.skipped.push(path),
            Err(reason) => self.refused.push(Refusal { path, reason }),
        }

        self
    }

    /// Tells what differs between the operations of the document and those of the domains.
    fn compared(mut self, declared: &[String]) -> Self {
        let created: Vec<String> = self.created.iter().flat_map(|path| served(path)).collect();
        let skipped = self.skipped.iter().flat_map(|path| served(path));
        let known: Vec<String> = created.iter().cloned().chain(skipped).collect();
        self.missing = missing(declared, &known);
        self.added = missing(&created, declared);

        self
    }

    fn result(mut self) -> Result<Output, Failure> {
        if self.refused.is_empty() {
            return Ok(self.report());
        }

        self.error = Some("A domain was refused.");
        Err(self.report().into())
    }

    fn report(&self) -> Output {
        let created = if self.created.is_empty() { String::from("nothing") } else { self.created.join(", ") };
        let refused = self.refused.iter().map(|Refusal { path, reason }| format!("{path}, {reason}"));
        let text = [
            vec![format!("Created: {created}")],
            lines("Already there", &self.skipped),
            lines("Not created", &refused.collect::<Vec<_>>()),
            lines("To write by hand", &self.missing),
            lines("Not in the document", &self.added),
        ];

        Output { json: json!(self), text: text.concat().join("\n") }
    }
}

/// A line for each value, after what it is.
fn lines(title: &str, values: &[String]) -> Vec<String> {
    values.iter().map(|value| format!("{title}: {value}")).collect()
}
