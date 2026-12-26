//! The strict rules and the verification tasks of the Orbel repositories.
//!
//! `cargo xtask <task>` calls [`run`] in the core and in every project made from the skeleton, so that both obey
//! the same rules. The strict rules cover what rustc, clippy and rustfmt cannot measure: cyclomatic complexity,
//! statements, lines, nesting and parameters of a function, vague names, attributes that quiet a
//! lint or skip a test, public modules below a crate root, what each file or layer of a domain may use, and the pinned
//! configuration.

mod command;
mod condition;
mod crates;
mod expansion;
mod exposed;
mod files;
mod held;
mod leads;
mod macros;
mod manifest;
mod meter;
mod names;
mod outline;
mod pins;
mod place;
mod project;
mod role;
mod scope;
#[cfg(test)]
mod scratch;
mod signature;
mod source;
mod storage;
mod strict;
mod syntax;
mod task;
mod versions;
mod violation;

pub use names::vague_word;
pub use task::{Checked, check, run};
