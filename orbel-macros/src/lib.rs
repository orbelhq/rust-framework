//! The derive macros of Orbel. Use them through the crate `orbel`, which re-exports them.

mod choice;
mod input;

use proc_macro::TokenStream;
use syn::{Error, parse};

/// Reads a struct with named fields from the body or the query string of a request.
///
/// The type of a field says how it is read. `#[input(...)]` adds rules to it: `email`, `url`, `min = 3`, `max = 80`,
/// and `name = "type"` for a name that the wire writes otherwise.
#[proc_macro_derive(Input, attributes(input))]
pub fn derive_input(tokens: TokenStream) -> TokenStream {
    parse(tokens).and_then(|declared| input::expand(&declared)).unwrap_or_else(Error::into_compile_error).into()
}

/// Reads an enum without fields from the name of one of its variants, in snake case, or as `#[choice("-id")]`
/// writes it.
#[proc_macro_derive(Choice, attributes(choice))]
pub fn derive_choice(tokens: TokenStream) -> TokenStream {
    parse(tokens).and_then(|declared| choice::expand(&declared)).unwrap_or_else(Error::into_compile_error).into()
}
