use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::{fs, io};

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::Error;

use crate::domain::Domain;

/// What `src/` holds that is no domain.
const OTHERS: [&str; 5] = ["bin", "bootstrap", "database", "lib", "main"];

/// The code of the function `api` of the project whose code is in this folder.
pub(crate) fn api(source: &Path) -> Result<TokenStream, Error> {
    let domains = domains(source)?.iter().map(Domain::code).collect::<Result<Vec<_>, Error>>()?;

    Ok(quote! {
        /// The API: what the project adds to Orbel, then its domains.
        #[must_use]
        pub fn api(config: ::orbel::Config) -> ::orbel::App {
            crate::bootstrap::configure(::orbel::App::new(config)).domains([#(#domains),*])
        }
    })
}

/// The domains that the folder holds, in the order of their names.
fn domains(source: &Path) -> Result<Vec<Domain>, Error> {
    let names = names(source).map_err(|error| refusal(&format!("{}: {error}", source.display())))?;
    let domains = names.iter().filter(|name| !OTHERS.contains(&name.as_str())).map(|name| Domain::read(source, name));

    domains.collect()
}

/// The names of the modules at the root of the folder: `users` for `users.rs`, and for `users/`.
fn names(source: &Path) -> io::Result<BTreeSet<String>> {
    let entries = fs::read_dir(source)?.collect::<io::Result<Vec<_>>>()?;
    let paths = entries.iter().map(fs::DirEntry::path);
    let modules = paths.filter(|path| path.is_dir() || path.extension() == Some(OsStr::new("rs")));

    Ok(modules.filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned())).collect())
}

/// Why the crate does not compile, where it calls the macro.
pub(crate) fn refusal(reason: &str) -> Error {
    Error::new(Span::call_site(), reason)
}

#[cfg(test)]
mod tests;
