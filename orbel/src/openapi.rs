//! What each route takes and answers, as an `OpenAPI` 3.1 document written from the types of its handler.

mod document;
mod operation;

pub(crate) use document::{Info, document};
pub use operation::Operation;
