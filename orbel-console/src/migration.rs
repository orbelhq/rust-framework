use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::Path;

use orbel::{Config, Database};
use serde_json::{Value, json};
use sqlx::migrate::{Migration, Migrator};

use crate::command::{Make, Migrations};
use crate::output::{Failure, Output, aligned};

/// Applies the migrations, or tells which ones are applied.
pub(crate) async fn run(
    migrations: Option<&Migrator>,
    config: &Config,
    instead: Option<Migrations>,
) -> Result<Output, Failure> {
    let migrations = migrations.ok_or_else(|| Failure::new("No migrations: call `Console::migrations`."))?;
    let address = config.database_url.as_ref();
    let address =
        address.ok_or_else(|| Failure::new("No database: set DATABASE_URL, such as sqlite:storage/api.sqlite."))?;
    let database = Database::connect(address).await?;
    let applied = database.applied(migrations).await?;

    if instead.is_some() { Ok(status(migrations, &applied)) } else { apply(&database, migrations, &applied).await }
}

async fn apply(database: &Database, migrations: &Migrator, applied: &BTreeSet<i64>) -> Result<Output, Failure> {
    database.migrate(migrations).await?;
    let new: Vec<String> =
        migrations.iter().filter(|migration| !applied.contains(&migration.version)).map(name).collect();
    let lines: Vec<String> = new.iter().map(|name| format!("Applied: {name}")).collect();
    let text = if new.is_empty() { String::from("Nothing to migrate.") } else { lines.join("\n") };

    Ok(Output { json: json!({ "applied": new }), text })
}

fn status(migrations: &Migrator, applied: &BTreeSet<i64>) -> Output {
    let known = migrations.iter().map(|migration| (name(migration), applied.contains(&migration.version)));
    let known: Vec<(String, bool)> = known.collect();
    let listed: Vec<Value> = known.iter().map(|(name, applied)| json!({ "name": name, "applied": applied })).collect();
    let head = [vec![String::from("MIGRATION"), String::from("STATE")]];
    let rows = known.into_iter().map(|(name, applied)| vec![name, state(applied).to_owned()]);
    let text = aligned(&head.into_iter().chain(rows).collect::<Vec<_>>());

    Output { json: json!({ "migrations": listed }), text }
}

const fn state(applied: bool) -> &'static str {
    if applied { "applied" } else { "pending" }
}

/// The name of the file of a migration, without its extension: `0001_create_users`.
fn name(migration: &Migration) -> String {
    format!("{:04}_{}", migration.version, migration.description.replace(' ', "_"))
}

/// Creates the next migration of the folder, an empty file.
pub(crate) fn make(file: Make) -> Result<Output, Failure> {
    let Make::Migration { name, folder } = file;

    if !is_plain(&name) {
        return Err(Failure::new(format!("{name:?} is not a name such as create_orders.")));
    }

    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{:04}_{name}.sql", last(&folder)? + 1));
    File::create_new(&path)?;

    Ok(Output { json: json!({ "created": path }), text: format!("Created: {}", path.display()) })
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// The highest version among the files of the folder, 0 when it has none.
fn last(folder: &Path) -> Result<i64, Failure> {
    let files = fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;

    Ok(files.iter().filter_map(|file| version(&file.file_name())).max().unwrap_or_default())
}

fn version(name: &OsStr) -> Option<i64> {
    name.to_str()?.split_once('_')?.0.parse().ok()
}
