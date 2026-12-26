use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use toml::{Table, Value};

/// The crates that speak to a database.
const DRIVERS: [&str; 24] = [
    "cassandra_cpp",
    "cdrs_tokio",
    "clickhouse",
    "diesel",
    "diesel_async",
    "duckdb",
    "libsql",
    "mongodb",
    "mysql",
    "mysql_async",
    "neo4rs",
    "odbc_api",
    "oracle",
    "postgres",
    "rusqlite",
    "scylla",
    "sea_orm",
    "sqlite",
    "sqlx",
    "sqlx_core",
    "surrealdb",
    "tiberius",
    "tokio_postgres",
    "welds",
];
/// The crates of the core, which hold the storage and much more: their names say which one is of it.
const CORE: [&str; 3] = ["orbel", "orbel_check", "orbel_console"];
/// The tables of a manifest that list what the code of `src/` names.
const TABLES: [&str; 1] = ["dependencies"];

/// The crates of a project, by the name that its code gives them.
#[derive(Debug, Default)]
pub(crate) struct Crates {
    /// The name of the package that each one is: `orbel` for `core = { package = "orbel" }`.
    packages: BTreeMap<String, String>,
    /// The packages that speak to a database, by themselves or by what they depend on.
    storage: BTreeSet<String>,
    /// The name of the library of the project, which its binaries use.
    library: Option<String>,
}

impl Crates {
    /// The crates that the manifest at `root` lists, for every system, and what `Cargo.lock` says of them.
    pub(crate) fn of(root: &Path) -> Self {
        let manifest = read(&root.join("Cargo.toml"));
        let everywhere = TABLES.iter().filter_map(|name| manifest.get(*name)?.as_table());
        let packages = everywhere.chain(targets(&manifest)).flatten().map(package).collect();

        Self { packages, storage: storage(&read(&root.join("Cargo.lock"))), library: library(&manifest) }
    }

    /// Tells whether the project depends on the package.
    pub(crate) fn is_listed(&self, package: &str) -> bool {
        self.packages.values().any(|listed| listed == package)
    }

    /// The package that the name is, or `crate` for the library of the project.
    pub(crate) fn package<'own>(&'own self, name: &'own str) -> &'own str {
        if self.library.as_deref() == Some(name) {
            return "crate";
        }

        self.packages.get(name).map_or(name, String::as_str)
    }

    pub(crate) fn is_storage(&self, package: &str) -> bool {
        DRIVERS.contains(&package) || self.storage.contains(package)
    }
}

fn read(file: &Path) -> Table {
    fs::read_to_string(file).ok().and_then(|text| text.parse().ok()).unwrap_or_default()
}

/// The dependencies of a manifest for some systems only.
fn targets(manifest: &Table) -> impl Iterator<Item = &Table> {
    let targets = manifest.get("target").and_then(Value::as_table).into_iter().flat_map(Table::values);

    targets.flat_map(|target| TABLES.iter().filter_map(|name| target.get(*name)?.as_table()))
}

fn package((name, dependency): (&String, &Value)) -> (String, String) {
    let package = dependency.get("package").and_then(Value::as_str).unwrap_or(name);

    (in_code(name), in_code(package))
}

fn library(manifest: &Table) -> Option<String> {
    let named = |table: &str| manifest.get(table)?.get("name")?.as_str().map(in_code);

    named("lib").or_else(|| named("package"))
}

/// The name of a package in the code.
fn in_code(name: &str) -> String {
    name.replace('-', "_")
}

/// The packages of a lock file that a driver is under, but for what comes with the core.
fn storage(lock: &Table) -> BTreeSet<String> {
    let packages: Vec<&Table> =
        lock.get("package").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_table).collect();
    let mut known: BTreeSet<String> = DRIVERS.iter().map(|name| (*name).to_owned()).collect();

    loop {
        let above: Vec<String> = packages.iter().filter_map(|package| above(package, &known)).collect();

        if above.is_empty() {
            return known;
        }

        known.extend(above);
    }
}

/// The name of a package that is not known yet, and that depends on one that is.
fn above(package: &Table, known: &BTreeSet<String>) -> Option<String> {
    let name = in_code(package.get("name")?.as_str()?);
    let mut needed = package.get("dependencies")?.as_array()?.iter().filter_map(Value::as_str);
    let is_new = !known.contains(&name) && !CORE.contains(&name.as_str());

    // A dependency is written with its version when the project has two of them.
    let is_known = |entry: &str| known.contains(&in_code(entry.split(' ').next().unwrap_or(entry)));

    (is_new && needed.any(is_known)).then_some(name)
}
