use std::error::Error;
use std::fmt;
use std::io::{self, Write};

use serde_json::{Value, json};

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
    fn shown(self, json: bool) -> String {
        if json { self.json.to_string() } else { self.text }
    }
}

impl Failure {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        let text = reason.into();

        Self(Output { json: json!({ "error": text }), text })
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

        Self { code: 1, output: String::new(), errors: reason.text + "\n" }
    }

    /// A command that has nothing to say prints no line.
    fn printed(code: u8, output: String) -> Self {
        let output = if output.is_empty() { output } else { output + "\n" };

        Self { code, output, errors: String::new() }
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
    pub(crate) fn print(&self) -> u8 {
        let written = write!(io::stdout(), "{}", self.output).and_then(|()| write!(io::stderr(), "{}", self.errors));

        if written.is_ok() { self.code } else { 1 }
    }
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
