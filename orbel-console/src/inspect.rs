use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::output::{Failure, Output, Row, aligned};

/// The routes of the document: their method, their path and what they do.
pub(crate) fn routes(openapi: &Value) -> Output {
    let paths = openapi.get("paths").and_then(Value::as_object).into_iter().flatten();
    let routes: Vec<Row> = paths.flat_map(|(path, operations)| on_path(path, operations)).collect();
    let listed: Vec<Value> = routes.iter().map(|route| described(route)).collect();
    let head = ["METHOD", "PATH", "SESSION", "SUMMARY"].map(String::from).to_vec();

    Output { json: json!({ "routes": listed }), text: aligned(&[vec![head], routes].concat()) }
}

fn on_path(path: &str, operations: &Value) -> Vec<Row> {
    let operations = operations.as_object().into_iter().flatten();

    operations.map(|(method, operation)| route(method, path, operation)).collect()
}

fn route(method: &str, path: &str, operation: &Value) -> Row {
    let summary = operation.get("summary").and_then(Value::as_str).unwrap_or_default();
    let session = if operation.get("security").is_some() { "required" } else { "" };

    vec![method.to_uppercase(), path.to_owned(), session.to_owned(), summary.to_owned()]
}

fn described(route: &[String]) -> Value {
    let [method, path, session, summary] = route else { return Value::Null };

    json!({ "method": method, "path": path, "session": !session.is_empty(), "summary": summary })
}

/// The document, printed or written to a file.
pub(crate) fn document(openapi: &Value, file: Option<&Path>) -> Result<Output, Failure> {
    let text = serde_json::to_string_pretty(openapi)?;
    let Some(file) = file else { return Ok(Output { json: openapi.clone(), text }) };
    fs::write(file, text + "\n")?;

    Ok(Output { json: json!({ "written": file }), text: format!("Written: {}", file.display()) })
}
