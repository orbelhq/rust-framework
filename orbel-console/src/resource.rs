use std::collections::BTreeSet;
use std::path::Path;

use minijinja::value::{Serde, Value};
use minijinja::{Environment, UndefinedBehavior};
use orbel::{Config, Storage};
use serde_json::json;
use toml::Table;

use crate::command::Asking;
use crate::dialect::Dialect;
use crate::edit::declared;
use crate::field::Field;
use crate::migration;
use crate::names::Names;
use crate::output::{Failure, Output};
use crate::project::{self, Source, format, read, write};
use crate::version::{APP, last, opened};

/// The files of a domain and their templates: `*` stands for its module, `?` for its model.
const TEMPLATES: [(&str, &str); 8] = [
    ("src/*.rs", include_str!("../templates/exports.rs.jinja")),
    ("src/*/routes.rs", include_str!("../templates/routes.rs.jinja")),
    ("src/*/handlers.rs", include_str!("../templates/handlers.rs.jinja")),
    ("src/*/params.rs", include_str!("../templates/params.rs.jinja")),
    ("src/*/response.rs", include_str!("../templates/response.rs.jinja")),
    ("src/*/service.rs", include_str!("../templates/service.rs.jinja")),
    ("src/*/?.rs", include_str!("../templates/model.rs.jinja")),
    ("tests/feature/*.rs", include_str!("../templates/test.rs.jinja")),
];

/// The tests that call the API as a client does: one program, with a module for each domain.
const TESTS: &str = "tests/feature/main.rs";

/// The functions of a domain have a line for each field: a longer one would be over the limit of the project.
const MOST_FIELDS: usize = 16;

/// What to do once a domain is written.
pub(crate) const NEXT: &str = "Create its table: cargo orbel migrate";

/// A domain to write.
#[derive(Debug)]
pub(crate) struct Resource {
    pub(crate) names: Names,
    pub(crate) fields: Vec<Field>,
    /// The first version that serves it.
    pub(crate) version: u32,
}

/// The folder of the project, and its settings, which say what its database is.
pub(crate) type Project<'a> = (&'a Path, &'a Config);

/// Writes the domain that a line asks for, in version 1 and each later one.
pub(crate) fn make(Asking { names, fields }: Asking, project: Project<'_>) -> Result<Output, Failure> {
    let written = create(&Resource { names, fields, version: 1 }, project)?;
    format(project.0)?;

    Ok(Output::written(&written, NEXT))
}

/// Whether the project has a file of the domain.
pub(crate) fn is_present(resource: &Resource, folder: &Path) -> bool {
    present(resource, folder).is_some()
}

fn present(resource: &Resource, folder: &Path) -> Option<String> {
    TEMPLATES.iter().map(|(path, _)| placed(path, &resource.names)).find(|path| folder.join(path).exists())
}

/// Writes a domain, its table and its test, and opens its version; the files that it writes, whose code is
/// to format.
///
/// Nothing is written when a file of the domain exists, or when the project is not laid out as the skeleton is.
pub(crate) fn create(resource: &Resource, (folder, config): Project<'_>) -> Result<Vec<Source>, Failure> {
    check(resource, folder)?;
    let new = [domain(resource, folder)?, vec![table(resource, (folder, config))?]].concat();
    let changed = registered(resource, folder)?;
    new.iter().try_for_each(|file| project::create(folder, file))?;
    changed.iter().try_for_each(|file| write(folder, file))?;

    Ok([new, changed].concat())
}

fn check(resource: &Resource, folder: &Path) -> Result<(), Failure> {
    let names: BTreeSet<&str> = resource.fields.iter().map(|field| field.name.as_str()).collect();

    if names.len() < resource.fields.len() {
        return Err(Failure::new("Two fields have the same name."));
    }

    if names.len() > MOST_FIELDS {
        return Err(Failure::new(format!("{MOST_FIELDS} fields at most: put the others in a domain of their own.")));
    }

    present(resource, folder).map_or(Ok(()), |path| Err(Failure::new(format!("{path} already exists."))))
}

/// The path of a template for this domain.
fn placed(path: &str, names: &Names) -> String {
    path.replace('*', &names.module).replace('?', &names.file)
}

fn domain(resource: &Resource, folder: &Path) -> Result<Vec<Source>, Failure> {
    let words = words(resource, &library(folder)?);
    let filled =
        TEMPLATES.iter().map(|(path, template)| Ok((placed(path, &resource.names), filled(template, &words)?)));

    filled.collect()
}

/// The code of a template with these words.
pub(crate) fn filled(template: &str, words: &Value) -> Result<String, Failure> {
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Strict);

    Ok(environment.render_str(template, words.clone())?)
}

/// What the templates read.
fn words(Resource { names, fields, version }: &Resource, library: &str) -> Value {
    let entry = if *version == 1 { String::from("routes") } else { format!("routes_v{version}") };
    // A test changes the first field that has two values.
    let changed = fields.iter().position(Field::has_two_samples).unwrap_or_default();

    Serde(json!({
        "names": names,
        "fields": fields,
        "version": version,
        "entry": entry,
        "library": library,
        "changed": changed,
    }))
    .into()
}

/// The name of the library of the project, as its tests import it.
fn library(folder: &Path) -> Result<String, Failure> {
    let manifest: Table = read(folder, "Cargo.toml")?.parse()?;
    let name = ["lib", "package"].iter().find_map(|section| manifest.get(*section)?.get("name")?.as_str());

    name.map(|name| name.replace('-', "_")).ok_or_else(|| Failure::new("Cargo.toml names no package."))
}

/// The migration that creates the table of the domain, in the SQL of the database of the project.
fn table(Resource { names, fields, .. }: &Resource, (folder, config): Project<'_>) -> Result<Source, Failure> {
    let dialect = Dialect::of(Storage::new(config).pool()?);

    migration::next(folder, &format!("create_{}", names.module), &dialect.table(names, fields))
}

/// The files of the project that declare the domain and its test, and the one that opens its version.
fn registered(Resource { names, version, .. }: &Resource, folder: &Path) -> Result<Vec<Source>, Failure> {
    let module = &names.module;
    let library = declared(&read(folder, "src/lib.rs")?, module)?;
    let tests = declared(&tests(folder)?, module)?;
    let mut registered = vec![(String::from("src/lib.rs"), library), (TESTS.to_owned(), tests)];
    let app = read(folder, APP)?;

    if *version > last(&app)? {
        registered.push((APP.to_owned(), opened(&app, *version)?));
    }

    Ok(registered)
}

/// The code of the program of the tests, which the first domain starts.
fn tests(folder: &Path) -> Result<String, Failure> {
    if folder.join(TESTS).exists() {
        return read(folder, TESTS);
    }

    Ok(String::from("//! The API, as a client calls it.\n\n"))
}
