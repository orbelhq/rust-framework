//! The macro that finds the domains of a project of Orbel: see `orbel::project!()`.

use std::env;
use std::path::Path;

use proc_macro::TokenStream;
use syn::Error;

mod domain;
mod project;

/// The function `api` of a project: what `configure`, in `src/bootstrap/app.rs`, adds to Orbel, then the domains of
/// `src/`, in the order of their names.
///
/// ```text
/// mod bootstrap;
/// mod orders;
/// mod users;
///
/// orbel::project!();
/// ```
///
/// A domain is a module of the crate, `src/users.rs` and its folder, served by what it exports of its `module.rs` or
/// its `routes.rs`: `routes` in version 1 and each later one, unless `routes_v2` answers from version 2. The project
/// opens version 2 with `app.versions(2)`.
///
/// The crate does not compile when a domain has handlers and exports neither routes nor `webhooks`, when an entry
/// names no version, such as `routes_v02`, or when `src/lib.rs` does not declare the module of a domain.
#[proc_macro]
pub fn project(_: TokenStream) -> TokenStream {
    let folder = env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let code = project::api(&Path::new(&folder).join("src"));

    code.unwrap_or_else(Error::into_compile_error).into()
}
