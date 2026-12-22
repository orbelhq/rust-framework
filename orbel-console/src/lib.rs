//! The `orbel` command of an API: `cargo run --bin orbel -- routes`.
//!
//! A project has it as a binary of its own, which knows its API, its migrations and its seeds. Every command prints a
//! text, or one JSON object with `--json`, and exits with 0, 1 when it fails, or 2 when it is not written well.
//!
//! ```no_run
//! use std::error::Error;
//! use std::process::ExitCode;
//!
//! use orbel::{Api, App, Config};
//! use orbel_console::Console;
//!
//! async fn api(config: Config) -> Result<Api, Box<dyn Error>> {
//!     Ok(App::new(config).build()?)
//! }
//!
//! #[tokio::main(flavor = "current_thread")]
//! async fn main() -> ExitCode {
//!     Console::new(api).run(std::env::args_os()).await
//! }
//! ```

mod ai;
mod api;
mod calls;
mod command;
mod console;
mod default;
mod document;
mod edit;
mod field;
mod inspect;
mod literal;
mod mcp;
mod migration;
mod names;
mod operations;
mod output;
mod project;
mod resource;
mod samples;
mod schema;
mod version;

pub use console::Console;
pub use output::Outcome;
