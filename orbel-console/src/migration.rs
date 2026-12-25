use std::fs;
use std::path::Path;

use orbel::{App, DateTime, Storage};
use serde_json::{Value, json};
use sqlx::migrate::{Migration, Migrator};

use crate::command::Migrations;
use crate::console;
use crate::dialect::Dialect;
use crate::inspect::environment;
use crate::output::{Failure, Output, aligned};
use crate::project::{Source, create};
use crate::resource::{NEXT, Project};

const FOLDER: &str = "src/database/migrations";

/// Applies the migrations of the API, or tells which ones are applied.
pub(crate) async fn run(app: &App, instead: Option<Migrations>) -> Result<Output, Failure> {
    let migrations = declared(app)?;
    let applied = app.storage().pool()?.applied(migrations).await?;
    let known = migrations.iter().map(|migration| (name(migration), applied.get(&migration.version).copied()));
    let known: Vec<(String, Option<DateTime>)> = known.collect();

    if instead.is_some() { Ok(status(&known)) } else { apply(app, known).await }
}

fn declared(app: &App) -> Result<&Migrator, Failure> {
    let missing =
        || Failure::new("The API has no migrations: declare them with `.migrations(...)` in src/bootstrap/app.rs.");

    app.migrator().ok_or_else(missing)
}

/// Erases the database, then applies the migrations again. It asks nothing, so that it does the same in a script:
/// `APP_ENV` alone, `production` by default, protects the database of a server.
pub(crate) async fn reset(app: &App) -> Result<Output, Failure> {
    let config = app.config();

    if !config.is_development()? {
        return Err(Failure::new(format!(
            "orbel db reset erases the whole database: it runs with APP_ENV=local, development or testing only, \
             not {:?}.",
            environment(config)?
        )));
    }

    declared(app)?;
    app.storage().pool()?.erase().await?;
    let Output { json, text } = run(app, None).await?;

    Ok(Output::new(json, format!("Erased the database.\n{text}")))
}

async fn apply(app: &App, known: Vec<(String, Option<DateTime>)>) -> Result<Output, Failure> {
    app.migrate().await?;
    let new: Vec<String> = known.into_iter().filter(|(_, applied)| applied.is_none()).map(|(name, _)| name).collect();
    let lines: Vec<String> = new.iter().map(|name| format!("Applied: {name}")).collect();
    let text = if new.is_empty() { String::from("Nothing to migrate.") } else { lines.join("\n") };

    Ok(Output::new(json!({ "applied": new }), text))
}

fn status(known: &[(String, Option<DateTime>)]) -> Output {
    let listed = known.iter().map(|(name, applied)| json!({ "name": name, "applied_at": applied }));
    let listed: Vec<Value> = listed.collect();
    let head = [vec![String::from("MIGRATION"), String::from("APPLIED AT")]];
    let rows = known.iter().map(|(name, applied)| vec![name.clone(), when(*applied)]);
    let text = aligned(&head.into_iter().chain(rows).collect::<Vec<_>>());

    Output::new(json!({ "migrations": listed }), text)
}

fn when(applied: Option<DateTime>) -> String {
    let moment = applied.map(|moment| json!(moment).as_str().unwrap_or_default().to_owned());

    moment.unwrap_or_else(|| String::from("pending"))
}

/// The name of the file of a migration: `0001_create_users.sql`.
fn name(migration: &Migration) -> String {
    format!("{:04}_{}.sql", migration.version, migration.description.replace(' ', "_"))
}

/// Creates the next migration of the project, which has no statement yet, or that of the idempotent routes. Only this
/// one needs the settings, which say what the database is.
pub(crate) fn make(name: &str, (folder, settings): console::Project<'_>) -> Result<Output, Failure> {
    if name == "idempotency" {
        return make_keys((folder, &settings?));
    }

    if !is_plain(name) {
        return Err(Failure::new(format!("{name:?} is not a name such as create_orders.")));
    }

    let created = next(folder, name, "")?;
    create(folder, &created)?;

    Ok(Output::written(&[created], "Write its SQL, then apply it: cargo orbel migrate"))
}

/// The name of the migration that the idempotent routes need.
const KEYS: &str = "create_idempotency_keys";

/// Creates the migration of the table of the idempotent routes, once: a second one would create the same table, and
/// fail.
fn make_keys((folder, config): Project<'_>) -> Result<Output, Failure> {
    if let Some(present) = files(&folder.join(FOLDER))?.iter().find(|file| is_named(file, KEYS)) {
        return Err(Failure::new(format!("{FOLDER}/{present} exists already: nothing was written.")));
    }

    let created = next(folder, KEYS, &Dialect::of(Storage::new(config).pool()?).keys())?;
    create(folder, &created)?;

    Ok(Output::written(&[created], NEXT))
}

fn is_named(file: &str, name: &str) -> bool {
    file.split_once('_').is_some_and(|(_, rest)| rest == format!("{name}.sql"))
}

/// The next migration of the project, with these statements.
pub(crate) fn next(folder: &Path, name: &str, statements: &str) -> Result<Source, Failure> {
    let path = format!("{FOLDER}/{:04}_{name}.sql", last(&folder.join(FOLDER))? + 1);

    Ok((path, format!("-- {name}: applied once by `orbel migrate`, in a transaction.\n{statements}")))
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// The highest version among the files of the folder, 0 when it has none.
fn last(folder: &Path) -> Result<i64, Failure> {
    Ok(files(folder)?.iter().filter_map(|file| version(file)).max().unwrap_or_default())
}

/// The names of the files of the folder, none when it does not exist.
fn files(folder: &Path) -> Result<Vec<String>, Failure> {
    if !folder.exists() {
        return Ok(Vec::new());
    }

    let files = fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;

    Ok(files.iter().filter_map(|file| file.file_name().into_string().ok()).collect())
}

fn version(name: &str) -> Option<i64> {
    name.split_once('_')?.0.parse().ok()
}
