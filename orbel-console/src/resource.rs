use std::collections::BTreeSet;
use std::path::Path;

use minijinja::value::{Serde, Value};
use minijinja::{Environment, UndefinedBehavior};
use serde_json::json;
use toml::Table;

use crate::command::Resource;
use crate::edit::{declared, imported, merged};
use crate::output::{Failure, Output};
use crate::project::{Source, format, read, write};
use crate::version::path;

/// The files of a domain, `*` being its module, and their templates: its façade, its four layers, its test.
const TEMPLATES: [(&str, &str); 6] = [
    ("src/*.rs", include_str!("../templates/facade.rs.jinja")),
    ("src/*/interface.rs", include_str!("../templates/interface.rs.jinja")),
    ("src/*/application.rs", include_str!("../templates/application.rs.jinja")),
    ("src/*/domain.rs", include_str!("../templates/domain.rs.jinja")),
    ("src/*/infrastructure.rs", include_str!("../templates/infrastructure.rs.jinja")),
    ("tests/*.rs", include_str!("../templates/test.rs.jinja")),
];

/// The function of the routes of a domain, in the file of its version.
const ROUTES: &str = include_str!("../templates/routes.rs.jinja");

/// Writes the domain that a line asks for.
pub(crate) fn make(asked: &Resource) -> Result<Output, Failure> {
    let created = create(asked)?;

    Ok(report(asked, &created))
}

/// Writes a domain and its test, and adds its routes to its version; the files that it creates.
///
/// Nothing is written when a file of the domain exists,
/// or when the project is not laid out as the skeleton is.
pub(crate) fn create(asked: &Resource) -> Result<Vec<Source>, Failure> {
    check(asked)?;
    let created = domain(asked)?;
    let changed = registered(asked)?;
    created.iter().chain(&changed).try_for_each(|file| write(&asked.folder, file))?;
    format(&asked.folder)?;

    Ok(created)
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
    let words = words(asked)?;
    let filled = TEMPLATES
        .iter()
        .map(|(path, template)| Ok((path.replace('*', &asked.names.module), filled(template, &words)?)));

    filled.collect()
}

fn filled(template: &str, words: &Value) -> Result<String, Failure> {
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Strict);

    Ok(environment.render_str(template, words.clone())?)
}

/// What the templates read.
fn words(Resource { names, fields, version, folder }: &Resource) -> Result<Value, Failure> {
    let library = library(folder)?;

    Ok(Serde(json!({ "names": names, "fields": fields, "version": version, "library": library })).into())
}

/// The name of the library of the project, as its tests import it.
fn library(folder: &Path) -> Result<String, Failure> {
    let manifest: Table = read(folder, "Cargo.toml")?.parse()?;
    let name = ["lib", "package"].iter().find_map(|section| manifest.get(*section)?.get("name")?.as_str());

    name.map(|name| name.replace('-', "_")).ok_or_else(|| Failure::new("Cargo.toml names no package."))
}

/// The files of the project that declare the domain and its routes.
fn registered(asked: &Resource) -> Result<[Source; 2], Failure> {
    let module = &asked.names.module;
    let library = declared(&read(&asked.folder, "src/lib.rs")?, module)?;
    let file = path(asked.version);
    let version = merged(&read(&asked.folder, &file)?, &format!("{module}(storage)"))?;
    let version = imported(&version, module)? + &filled(ROUTES, &words(asked)?)?;

    Ok([(String::from("src/lib.rs"), library), (file, version)])
}

fn report(asked: &Resource, created: &[Source]) -> Output {
    let files: Vec<&str> = created.iter().map(|(path, _)| path.as_str()).collect();
    let route = format!("/v{}/{}", asked.version, asked.names.path);
    let text = format!(
        "Created: {}\nAdded to {}: the routes are served under {route}.\n\
         With STORAGE_DRIVER=database, create the table: orbel make migration create_{}.",
        files.join(", "),
        path(asked.version),
        asked.names.module,
    );

    Output { json: json!({ "files": files, "routes": route }), text }
}
