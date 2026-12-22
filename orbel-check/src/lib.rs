//! The strict rules and the verification tasks of the Orbel repositories.
//!
//! `cargo xtask <task>` calls [`run`] in the core and in every project made from the skeleton, so that both obey
//! the same rules. The strict rules cover what rustc, clippy and rustfmt cannot measure: cyclomatic complexity,
//! statements, lines and nesting of a function, parameters of a constructor, vague names, attributes that quiet a
//! lint or skip a test, public modules below a crate root, the layers of a domain, and the pinned configuration.

mod command;
mod condition;
mod expansion;
mod files;
mod layer;
mod manifest;
mod meter;
mod names;
mod pins;
#[cfg(test)]
mod scratch;
mod source;
mod strict;
mod syntax;
mod task;
mod versions;
mod violation;

pub use names::vague_word;
pub use task::run;
