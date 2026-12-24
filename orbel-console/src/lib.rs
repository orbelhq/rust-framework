//! The `orbel` command of an API: `cargo orbel routes`.
//!
//! A project has it as a binary of its own, `src/bin/orbel.rs`, which knows its API. Every command prints a text, or
//! one JSON object with `--json`, and exits with 0, 1 when it fails, or 2 when it is not written well.
//!
//! ```no_run
//! use std::process::ExitCode;
//!
//! use orbel::{App, Config};
//! use orbel_console::Console;
//!
//! fn api(config: Config) -> App {
//!     App::new(config)
//! }
//!
//! #[tokio::main]
//! async fn main() -> ExitCode {
//!     Console::new(api).run().await
//! }
//! ```

mod ai;
mod api;
mod command;
mod console;
mod dialect;
mod document;
mod edit;
mod field;
mod inspect;
mod literal;
#[cfg(feature = "mcp")]
mod mcp;
mod migration;
mod names;
mod output;
mod process;
mod project;
mod resource;
mod samples;
mod schema;
mod seed;
mod version;

pub use console::Console;
pub use output::Outcome;
