use std::path::{Path, PathBuf};
use std::{fs, iter};

use orbel::{Api, App, Config, ConfigError, Endpoint, Pool};
use serde_json::{Value, json};

use crate::command::Inspect;
use crate::output::{Failure, Output, aligned};

/// Answers a question on the API.
pub(crate) fn answer(question: Inspect, app: App, folder: &Path) -> Result<Output, Failure> {
    let api = app.build()?;

    match question {
        Inspect::Routes => Ok(routes(&api)),
        Inspect::Openapi { output } => document(&api, output.map(|file| folder.join(file))),
        Inspect::About => about(&api),
    }
}

fn about(api: &Api) -> Result<Output, Failure> {
    let config = api.config();
    let known = json!({
        "orbel": env!("CARGO_PKG_VERSION"),
        "rust": env!("CARGO_PKG_RUST_VERSION"),
        "environment": environment(config)?,
        "debug": config.debug,
        "database": driver(api.storage().pool()?),
        "routes": api.endpoints().len(),
    });
    let rows = known.as_object().into_iter().flatten();
    let rows: Vec<_> = rows.map(|(name, value)| vec![name.clone(), plain(value)]).collect();
    let text = aligned(&rows);

    Ok(Output::new(known, text))
}

/// Where the API runs, by `APP_ENV`.
pub(crate) fn environment(config: &Config) -> Result<String, ConfigError> {
    Ok(config.variables.get("APP_ENV")?.unwrap_or_else(|| String::from("production")))
}

const fn driver(pool: &Pool) -> &'static str {
    match pool {
        #[cfg(feature = "sqlite")]
        Pool::Sqlite(_) => "sqlite",
        #[cfg(feature = "postgres")]
        Pool::Postgres(_) => "postgres",
        #[cfg(feature = "mysql")]
        Pool::MySql(_) => "mysql",
    }
}

/// The value as a person reads it: a text without its quotes, and nothing for a `null`.
fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The routes by version, with their handler and what they do; with their input for a program.
pub(crate) fn routes(api: &Api) -> Output {
    let listed: Vec<Value> = api.endpoints().iter().map(described).collect();
    let columns = ["method", "path", "version", "handler", "summary"];
    let row = |route: &Value| columns.iter().filter_map(|column| route.get(*column)).map(plain).collect();
    let rows = iter::once(columns.map(str::to_uppercase).to_vec()).chain(listed.iter().map(row));
    let table = aligned(&rows.collect::<Vec<_>>());
    let pending = api.pending().iter().map(|entry| format!("\nNot served, as its version is not open: {entry}"));
    let text = iter::once(table).chain(pending).collect::<String>();

    Output::new(json!({ "routes": listed, "pending": api.pending() }), text)
}

fn described(endpoint: &Endpoint) -> Value {
    let Endpoint { method, path, handler, summary, is_tool, input } = endpoint;
    let version = path.split('/').nth(1).and_then(|part| part.strip_prefix('v')?.parse::<u32>().ok());

    json!({
        "method": method.as_str(),
        "path": path,
        "version": version,
        // Without the name of the crate, which is the project.
        "handler": handler.split_once("::").map_or(*handler, |(_, name)| name),
        "summary": summary,
        "tool": is_tool,
        "input": input,
    })
}

/// The document, printed or written to a file.
fn document(api: &Api, file: Option<PathBuf>) -> Result<Output, Failure> {
    let text = serde_json::to_string_pretty(api.openapi())?;
    let Some(file) = file else { return Ok(Output::new(api.openapi().clone(), text)) };
    fs::write(&file, text + "\n")?;

    Ok(Output::new(json!({ "written": file }), format!("Written: {}", file.display())))
}
