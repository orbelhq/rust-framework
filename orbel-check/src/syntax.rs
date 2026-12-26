use std::path::Path;

use proc_macro2::{Ident, TokenTree};
use syn::ext::IdentExt;
use syn::{ExprMethodCall, Meta, UseTree};

/// Files that start a crate inside `src/`, with the files of `src/bin/`.
const ROOT_FILES: [&str; 2] = ["src/lib.rs", "src/main.rs"];

/// A file that starts a crate: outside `src/`, or `src/lib.rs`, `src/main.rs` or a file of `src/bin/`.
pub(crate) fn is_crate_root(file: &Path) -> bool {
    let inside_src = file.components().any(|part| part.as_os_str() == "src");
    let root_file = ROOT_FILES.iter().any(|root| file.ends_with(root));

    !inside_src || root_file || file.parent().is_some_and(|folder| folder.ends_with("src/bin"))
}

/// The text of a name: `allow` for `r#allow`, which is the same one.
pub(crate) fn plain(ident: &Ident) -> String {
    ident.unraw().to_string()
}

/// The names in the path of an attribute, followed by the words of a `cfg_attr`, which may hold a hidden `allow`.
pub(crate) fn attribute_words(meta: &Meta) -> Vec<String> {
    let hidden = match meta {
        Meta::List(list) if last_name(meta.path()) == "cfg_attr" => {
            list.tokens.clone().into_iter().filter_map(word).collect()
        }
        _ => Vec::new(),
    };

    names(meta.path()).into_iter().chain(hidden).collect()
}

/// The last name of a path: `allow` for `clippy::allow`.
pub(crate) fn last_name(path: &syn::Path) -> String {
    path.segments.last().map(|segment| plain(&segment.ident)).unwrap_or_default()
}

/// The names of a path.
pub(crate) fn names(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|segment| plain(&segment.ident)).collect()
}

/// The names of each path that an import takes, without the name after `as`.
pub(crate) fn use_paths(tree: &UseTree) -> Vec<Vec<String>> {
    match tree {
        UseTree::Path(path) => prefixed(&plain(&path.ident), use_paths(&path.tree)),
        UseTree::Group(group) => group.items.iter().flat_map(use_paths).collect(),
        leaf => vec![vec![leaf_name(leaf)]],
    }
}

/// What an import brings: the name in the file, `*` for all of them, and the path.
pub(crate) fn imports(tree: &UseTree) -> Vec<(String, Vec<String>)> {
    renamed(tree).into_iter().map(|(name, path)| brought(name, path)).collect()
}

/// `use std::time::{self}` brings `time`, as `use std::time` does, and `use std::time::*` what this module has.
fn brought(name: String, path: Vec<String>) -> (String, Vec<String>) {
    match path.split_last() {
        Some((last, module)) if !module.is_empty() && (last == "self" || last == "*") => {
            let own = module.last().filter(|_| name == "self").cloned();

            (own.unwrap_or(name), module.to_vec())
        }
        _ => (name, path),
    }
}

/// The name after `as`, or the last one, of each path.
fn renamed(tree: &UseTree) -> Vec<(String, Vec<String>)> {
    match tree {
        UseTree::Path(path) => renamed(&path.tree)
            .into_iter()
            .map(|(name, rest)| (name, [vec![plain(&path.ident)], rest].concat()))
            .collect(),
        UseTree::Group(group) => group.items.iter().flat_map(renamed).collect(),
        UseTree::Rename(rename) => vec![(plain(&rename.rename), vec![plain(&rename.ident)])],
        leaf => vec![(leaf_name(leaf), vec![leaf_name(leaf)])],
    }
}

/// Tells whether the call asks the application, a seeder or a transaction for its storage.
pub(crate) fn is_storage_call(call: &ExprMethodCall) -> bool {
    call.method == "storage" && call.args.is_empty()
}

fn prefixed(first: &str, paths: Vec<Vec<String>>) -> Vec<Vec<String>> {
    paths.into_iter().map(|path| [vec![first.to_owned()], path].concat()).collect()
}

fn leaf_name(leaf: &UseTree) -> String {
    match leaf {
        UseTree::Name(name) => plain(&name.ident),
        UseTree::Rename(rename) => plain(&rename.ident),
        _ => String::from("*"),
    }
}

/// The word of a token, if it is one.
fn word(token: TokenTree) -> Option<String> {
    match token {
        TokenTree::Ident(ident) => Some(plain(&ident)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_crate_root;

    #[test]
    fn knows_the_files_that_start_a_crate() {
        for root in ["src/lib.rs", "xtask/src/main.rs", "src/bin/serve.rs", "tests/cli.rs", "build.rs"] {
            assert!(is_crate_root(Path::new(root)), "{root}");
        }

        assert!(!is_crate_root(Path::new("src/users.rs")));
        assert!(!is_crate_root(Path::new("orbel/src/http/router.rs")));
    }
}
