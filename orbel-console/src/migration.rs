use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use orbel::{App, DateTime};
use serde_json::{Value, json};
use sqlx::migrate::Migration;

use crate::command::Migrations;
use crate::output::{Failure, Output, aligned};
use crate::project::{Source, write};

const FOLDER: &str = "database/migrations";

/// Applies the migrations of the API, or tells which ones are applied.
pub(crate) async fn run(app: &App, instead: Option<Migrations>) -> Result<Output, Failure> {
    let missing =
        || Failure::new("The API has no migrations: declare them with `.migrations(...)` in src/bootstrap/app.rs.");
    let migrations = app.migrator().ok_or_else(missing)?;
    let applied = app.storage().pool()?.applied(migrations).await?;
    let known = migrations.iter().map(|migration| (name(migration), applied.get(&migration.version).copied()));
    let known: Vec<(String, Option<DateTime>)> = known.collect();

    if instead.is_some() { Ok(status(&known)) } else { apply(app, known).await }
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

/// Creates the next migration of the project, which has no statement yet.
pub(crate) fn make(name: &str, folder: &Path) -> Result<Output, Failure> {
    if !is_plain(name) {
        return Err(Failure::new(format!("{name:?} is not a name such as create_orders.")));
    }

    let created = next(folder, name, "")?;
    write(folder, &created)?;

    Ok(Output::written(&[created], "Write its SQL, then apply it: cargo orbel migrate"))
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
    if !folder.exists() {
        return Ok(0);
    }

    let files = fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;

    Ok(files.iter().filter_map(|file| version(&file.file_name())).max().unwrap_or_default())
}

fn version(name: &OsStr) -> Option<i64> {
    name.to_str()?.split_once('_')?.0.parse().ok()
}
