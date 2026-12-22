use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use minijinja::value::{Serde, Value};
use minijinja::{Environment, UndefinedBehavior};
use serde_json::json;
use toml::Table;

use crate::command::Resource;
use crate::edit::{declared, merged};
use crate::output::{Failure, Output};

/// The file of the routes of the version that takes the new ones.
const VERSION: &str = "src/routes/v1.rs";

/// The files of a domain, `*` being its module, and their templates.
const TEMPLATES: [(&str, &str); 5] = [
    ("src/*.rs", include_str!("../templates/domain.rs.jinja")),
    ("src/*/application.rs", include_str!("../templates/application.rs.jinja")),
    ("src/*/interface.rs", include_str!("../templates/interface.rs.jinja")),
    ("src/routes/*.rs", include_str!("../templates/routes.rs.jinja")),
    ("tests/*.rs", include_str!("../templates/test.rs.jinja")),
];

/// A file of the project, by its path from the root, and its code.
type Source = (String, String);

/// Writes a domain and its test, and adds its routes to version 1. Nothing is written when a file of the domain exists,
/// or when the project is not laid out as the skeleton is.
pub(crate) fn make(asked: &Resource) -> Result<Output, Failure> {
    check(asked)?;
    let created = domain(asked)?;
    let changed = registered(asked)?;
    created.iter().chain(&changed).try_for_each(|file| write(&asked.folder, file))?;
    format(&asked.folder)?;

    Ok(report(asked, &created))
}

fn check(asked: &Resource) -> Result<(), Failure> {
    let names: BTreeSet<&str> = asked.fields.iter().map(|field| field.name.as_str()).collect();
    let paths = TEMPLATES.map(|(path, _)| path.replace('*', &asked.names.module));

    if names.len() < asked.fields.len() {
        return Err(Failure::new("Two fields have the same name."));
    }

    let existing = paths.iter().find(|path| asked.folder.join(path).exists());

    existing.map_or(Ok(()), |path| Err(Failure::new(format!("{path} already exists."))))
}

fn domain(asked: &Resource) -> Result<Vec<Source>, Failure> {
    let library = library(&asked.folder)?;
    let words = Value::from(Serde(json!({ "names": asked.names, "fields": asked.fields, "library": library })));
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Strict);
    let filled = TEMPLATES.iter().map(|(path, template)| {
        Ok((path.replace('*', &asked.names.module), environment.render_str(template, words.clone())?))
    });

    filled.collect()
}

/// The name of the library of the project, as its tests import it.
fn library(folder: &Path) -> Result<String, Failure> {
    let manifest: Table = read(folder, "Cargo.toml")?.parse()?;
    let name = ["lib", "package"].iter().find_map(|section| manifest.get(*section)?.get("name")?.as_str());

    name.map(|name| name.replace('-', "_")).ok_or_else(|| Failure::new("Cargo.toml names no package."))
}

/// The files of the project that declare the domain and its routes.
fn registered(asked: &Resource) -> Result<[Source; 3], Failure> {
    let module = &asked.names.module;
    let library = declared(&read(&asked.folder, "src/lib.rs")?, module)?;
    let routes = declared(&read(&asked.folder, "src/routes.rs")?, module)?;
    let version = merged(&read(&asked.folder, VERSION)?, &format!("super::{module}::routes(storage)"))?;

    Ok([("src/lib.rs", library), ("src/routes.rs", routes), (VERSION, version)]
        .map(|(path, code)| (path.to_owned(), code)))
}

fn read(folder: &Path, path: &str) -> Result<String, Failure> {
    fs::read_to_string(folder.join(path)).map_err(|error| Failure::new(format!("{path}: {error}.")))
}

fn write(folder: &Path, (path, code): &Source) -> Result<(), Failure> {
    let path = folder.join(path);
    fs::create_dir_all(path.parent().unwrap_or(folder))?;

    Ok(fs::write(path, code)?)
}

/// Lays the code out as the project asks.
fn format(folder: &Path) -> Result<(), Failure> {
    let done = Command::new("cargo").arg("fmt").current_dir(folder).output()?;
    let errors = String::from_utf8_lossy(&done.stderr);

    if done.status.success() { Ok(()) } else { Err(Failure::new(format!("Files written, not formatted: {errors}"))) }
}

fn report(asked: &Resource, created: &[Source]) -> Output {
    let files: Vec<&str> = created.iter().map(|(path, _)| path.as_str()).collect();
    let route = format!("/v1/{}", asked.names.path);
    let text = format!(
        "Created: {}\nAdded to {VERSION}: the routes are served under {route}.\n\
         With STORAGE_DRIVER=database, create the table: orbel make migration create_{}.",
        files.join(", "),
        asked.names.module,
    );

    Output { json: json!({ "files": files, "routes": route }), text }
}
