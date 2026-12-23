//! What each route takes and answers, as an `OpenAPI` 3.1 document written from the types of its handler.

mod described;
mod document;
mod native;
mod operation;

pub(crate) use described::input;
#[cfg(feature = "mcp")]
pub(crate) use described::query_names;
pub(crate) use document::{Document, body_type, document, shows_resource};
pub use native::Describe;
pub use operation::Operation;
