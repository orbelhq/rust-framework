use std::error::Error;
use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::project::Source;

/// What a command gives back: a JSON object for a program, a text for a person.
#[derive(Debug)]
pub(crate) struct Output {
    pub(crate) json: Value,
    pub(crate) text: String,
}

/// Why a command failed: a JSON object for a program, a text for the person who ran it.
#[derive(Debug)]
pub(crate) struct Failure(Output);

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The exit code: 0, 1 when the command failed, 2 when it is not written well.
    pub code: u8,
    /// What it writes to the standard output.
    pub output: String,
    /// What it writes to the standard error.
    pub errors: String,
}

/// A row of a table of texts.
pub(crate) type Row = Vec<String>;

impl Output {
    pub(crate) fn new(json: Value, text: impl Into<String>) -> Self {
        Self { json, text: text.into() }
    }

    /// That of a command which has already shown all there is to say.
    pub(crate) fn silent() -> Self {
        Self::new(json!({ "done": true }), "")
    }

    /// The same output, with one more member in its JSON object.
    pub(crate) fn with(mut self, name: &str, value: &Value) -> Self {
        self.json.as_object_mut().into_iter().for_each(|members| drop(members.insert(name.to_owned(), value.clone())));
        self
    }

    /// The same output, with one more line in its text.
    pub(crate) fn and_line(self, line: String) -> Self {
        Self { text: [self.text, line].join("\n").trim_start().to_owned(), ..self }
    }

    /// That of a command which wrote these files of the project.
    pub(crate) fn written(files: &[Source], next: &str) -> Self {
        let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        let lines: Vec<String> = paths.iter().map(|path| format!("Written: {path}")).collect();

        Self::new(json!({ "files": paths, "next": next }), [lines.join("\n"), next.to_owned()].join("\n").trim_end())
    }

    fn shown(self, json: bool) -> String {
        if json { self.json.to_string() } else { self.text }
    }
}

impl Failure {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        let text = reason.into();

        Self(Output { json: json!({ "error": text }), text })
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn into_output(self) -> Output {
        self.0
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.text)
    }
}

/// What a command that failed did all the same.
impl From<Output> for Failure {
    fn from(done: Output) -> Self {
        Self(done)
    }
}

impl<E: Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::new(error.to_string())
    }
}

impl Outcome {
    pub(crate) fn of(result: Result<Output, Failure>, json: bool) -> Self {
        match result {
            Ok(output) => Self::printed(0, output.shown(json)),
            Err(failure) => Self::failed(failure, json),
        }
    }

    /// A program reads the error where it reads the results.
    fn failed(Failure(reason): Failure, json: bool) -> Self {
        if json {
            return Self::printed(1, reason.json.to_string());
        }

        Self { code: 1, output: String::new(), errors: line_of(reason.text) }
    }

    fn printed(code: u8, output: String) -> Self {
        Self { code, output: line_of(output), errors: String::new() }
    }

    /// What clap says of a line that it cannot read, or the help that the line asks for.
    pub(crate) fn refused(refusal: &clap::Error) -> Self {
        let text = refusal.render().to_string();

        if refusal.use_stderr() {
            return Self { code: 2, output: String::new(), errors: text };
        }

        Self { code: 0, output: text, errors: String::new() }
    }

    /// Writes both texts, and gives the exit code: 1 when they cannot be written.
    pub(crate) fn print(&self) -> ExitCode {
        let written = write!(io::stdout(), "{}", self.output).and_then(|()| write!(io::stderr(), "{}", self.errors));

        ExitCode::from(if written.is_ok() { self.code } else { 1 })
    }
}

/// The text and the end of its line. A command that has nothing to say prints no line.
fn line_of(text: String) -> String {
    if text.is_empty() { text } else { text + "\n" }
}

/// The rows in columns, as wide as their longest text.
pub(crate) fn aligned(rows: &[Row]) -> String {
    let columns = rows.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..columns).map(|column| width(rows, column)).collect();

    rows.iter().map(|row| line(row, &widths)).collect::<Vec<_>>().join("\n")
}

fn width(rows: &[Row], column: usize) -> usize {
    rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max().unwrap_or_default()
}

fn line(row: &Row, widths: &[usize]) -> String {
    let cells = row.iter().zip(widths).map(|(cell, width)| format!("{cell:width$}"));

    cells.collect::<Vec<_>>().join("  ").trim_end().to_owned()
}
