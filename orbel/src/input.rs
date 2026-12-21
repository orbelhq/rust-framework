//! The validated input of a request: each type of field says how it is read, and the rules what it accepts.
//!
//! `#[derive(Input)]` writes all of this for a struct; use this module to accept a type of your own as a field.

mod field;
mod fields;
mod number;
mod rule;
mod shape;
mod slot;

pub use field::{Field, Measured, Schema, Textual, choices};
pub use fields::{Fields, Sent};
pub use rule::Rule;
pub use shape::Shape;
pub use slot::{Patch, Slot};

/// The input of an endpoint, read from the JSON body by [`Body`](crate::Body) or from the query string by
/// [`Query`](crate::Query). Every wrong field is reported at once, in a `422`.
///
/// The type of a field says whether it must be sent: `T` is required, [`Option<T>`] may be missing, and
/// [`Patch<T>`] also accepts `null`.
///
/// ```
/// use orbel::Input;
///
/// #[derive(Debug, Input)]
/// struct CreateUser {
///     #[input(email, max = 254)]
///     email: String,
///     #[input(min = 13)]
///     age: Option<u32>,
/// }
/// ```
pub trait Input: Sized {
    /// Takes each field; `None` when one is wrong, which `fields` remembers.
    fn read(fields: &mut Fields) -> Option<Self>;

    /// Describes each field for the `OpenAPI` document, with the names and the rules that [`read`](Self::read) uses.
    fn describe(shape: &mut Shape);
}
