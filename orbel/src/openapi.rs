//! What each route takes and answers, as an `OpenAPI` 3.1 document written from the types of its handler.

mod document;
mod native;
mod operation;

pub(crate) use document::{Document, body_type, document, shows_resource};
pub use native::Describe;
pub use operation::Operation;
