use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{Error, Item, UseTree};

use crate::project::refusal;

/// What answers the requests in the folder of a domain: its handlers, or its layer `interfaces`, that version 1 named
/// `http`.
const ANSWERS: [&str; 6] = ["handlers.rs", "handlers", "interfaces.rs", "interfaces", "http.rs", "http"];

/// A module of `src/`, with what it exports for the API: `routes` for version 1, `routes_v2` for version 2.
pub(crate) struct Domain {
    name: String,
    entries: BTreeMap<u32, Ident>,
}

impl Domain {
    /// Reads the entries of the domain.
    ///
    /// It refuses one that would be left out without a word: an entry that names no version, and handlers without an
    /// entry. rustc refuses two entries of the same name.
    pub(crate) fn read(source: &Path, name: &str) -> Result<Self, Error> {
        let exports = exports(source, name)?;
        let has_webhooks = exports.iter().any(|export| export == "webhooks");
        let mut entries = BTreeMap::new();

        for export in exports {
            entries.extend(version(name, &export.to_string())?.map(|version| (version, export)));
        }

        let is_served = has_webhooks || !entries.is_empty();

        if !is_served && ANSWERS.iter().any(|file| source.join(name).join(file).exists()) {
            return Err(refusal(&format!(
                "the domain `{name}` answers nobody: export `routes`, of its `module.rs` or its `routes.rs`, in \
                 src/{name}.rs"
            )));
        }

        Ok(Self { name: name.to_owned(), entries })
    }

    /// The code that gives its entries to the core.
    pub(crate) fn code(&self) -> Result<TokenStream, Error> {
        let Self { name, entries } = self;
        let entries = entries.iter().map(|(version, entry)| {
            let module = syn::parse_str::<Ident>(name);
            let module = module.map_err(|_| refusal(&format!("src/{name}.rs has not the name of a module")))?;

            Ok(quote!(.entry(#version, crate::#module::#entry)))
        });
        let entries = entries.collect::<Result<Vec<_>, Error>>()?;

        Ok(quote!(::orbel::Domain::new(#name) #(#entries)*))
    }
}

/// The names that the file of a domain gives to its module, none without this file.
fn exports(source: &Path, name: &str) -> Result<Vec<Ident>, Error> {
    let code = fs::read_to_string(source.join(format!("{name}.rs"))).unwrap_or_default();
    let file = syn::parse_file(&code);
    let file = file.map_err(|error| refusal(&format!("src/{name}.rs does not parse: {error}")))?;

    Ok(file.items.iter().flat_map(exported).collect())
}

/// The names that a declaration gives to its module, when it is a function or an import.
fn exported(declared: &Item) -> Vec<Ident> {
    match declared {
        Item::Fn(function) => vec![function.sig.ident.clone()],
        Item::Use(import) => imported(&import.tree),
        _ => Vec::new(),
    }
}

fn imported(tree: &UseTree) -> Vec<Ident> {
    match tree {
        UseTree::Path(path) => imported(&path.tree),
        UseTree::Name(name) => vec![name.ident.clone()],
        UseTree::Rename(renamed) => vec![renamed.rename.clone()],
        UseTree::Group(group) => group.items.iter().flat_map(imported).collect(),
        UseTree::Glob(_) => Vec::new(),
    }
}

/// The version from which the entry of this name answers, none for what is no entry.
fn version(domain: &str, export: &str) -> Result<Option<u32>, Error> {
    if export == "routes" {
        return Ok(Some(1));
    }

    let suffix =
        export.strip_prefix("routes_v").filter(|suffix| suffix.starts_with(|first: char| first.is_ascii_digit()));
    let Some(suffix) = suffix else { return Ok(None) };
    let version = suffix.parse().ok().filter(|version: &u32| *version > 1 && version.to_string() == suffix);

    version.map(Some).ok_or_else(|| {
        refusal(&format!(
            "`{domain}::{export}` names no version: write `routes` for version 1, `routes_v2` for version 2"
        ))
    })
}
