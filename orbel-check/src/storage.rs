use crate::crates::Crates;

/// The names of `orbel` that open a table.
const CORE: [&str; 7] = ["Connection", "DatabaseSessions", "Pool", "Selection", "Storage", "Table", "Transaction"];
/// The names of `orbel` that a module or the start of the API gives to what opens the tables.
const HANDLES: [&str; 2] = ["DatabaseSessions", "Storage"];
/// The names of `sqlx` that read a row or write a value, and reach no database.
const ROWS: [&str; 18] = [
    "ColumnIndex",
    "Database",
    "Decode",
    "Encode",
    "Error",
    "FromRow",
    "MySql",
    "Postgres",
    "Result",
    "Row",
    "Sqlite",
    "Type",
    "TypeInfo",
    "ValueRef",
    "decode",
    "encode",
    "error",
    "types",
];
/// How the names of a driver of `sqlx` that only read a row end, such as `sqlx::sqlite::SqliteRow`.
const OF_A_ROW: [&str; 5] = ["Row", "TypeInfo", "ValueRef", "ArgumentValue", "Arguments"];

/// Tells whether the path, from the name of its crate, is one of the storage. A model still derives `sqlx::FromRow`.
pub(crate) fn is_storage(path: &[String], crates: &Crates) -> bool {
    let Some((first, rest)) = path.split_first() else { return false };
    let second = rest.first().map(String::as_str).unwrap_or_default();

    if first == "orbel" {
        // `App::storage` is another way to write `app.storage()`.
        return CORE.contains(&second) || path.last().is_some_and(|last| last == "storage");
    }

    crates.is_storage(first) && second != "FromRow"
}

/// Tells whether a value of the path reaches a database: the reading of a row does not.
pub(crate) fn opens(path: &[String], crates: &Crates) -> bool {
    is_storage(path, crates) && !is_of_a_row(path)
}

/// Tells whether the path is what a module or the start of the API gives to the core, or to what opens the tables: the
/// storage, the sessions that the database keeps, or the migrations.
pub(crate) fn is_given(path: &[String]) -> bool {
    let is_handle = is_named(path, "orbel", &HANDLES) && path.len() == 2;

    is_handle || builds_sessions(path) || is_named(path, "sqlx", &["migrate"])
}

/// Tells whether the path builds the sessions of the database, which take the storage.
pub(crate) fn builds_sessions(path: &[String]) -> bool {
    is_named(path, "orbel", &["DatabaseSessions"])
}

fn is_of_a_row(path: &[String]) -> bool {
    is_named(path, "sqlx", &ROWS) || (is_named(path, "sqlx", &["mysql", "postgres", "sqlite"]) && ends_as_a_row(path))
}

fn ends_as_a_row(path: &[String]) -> bool {
    matches!(path, [_, _, .., last] if path.len() > 2 && OF_A_ROW.iter().any(|end| last.ends_with(end)))
}

fn is_named(path: &[String], first: &str, seconds: &[&str]) -> bool {
    matches!(path, [own, second, ..] if own == first && seconds.contains(&second.as_str()))
}
