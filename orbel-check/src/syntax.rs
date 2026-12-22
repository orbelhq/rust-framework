use std::path::Path;

use proc_macro2::{Ident, TokenTree};
use syn::ext::IdentExt;
use syn::visit::Visit;
use syn::{FnArg, Meta, Signature, UseTree};

/// Files that start a crate inside `src/`, with the files of `src/bin/`.
const ROOT_FILES: [&str; 2] = ["src/lib.rs", "src/main.rs"];

/// A file that starts a crate: outside `src/`, or `src/lib.rs`, `src/main.rs` or a file of `src/bin/`.
pub(crate) fn is_crate_root(file: &Path) -> bool {
    let inside_src = file.components().any(|part| part.as_os_str() == "src");
    let root_file = ROOT_FILES.iter().any(|root| file.ends_with(root));

    !inside_src || root_file || file.parent().is_some_and(|folder| folder.ends_with("src/bin"))
}

/// An associated function without `self` that returns `Self`, alone or inside another type.
pub(crate) fn is_constructor(signature: &Signature) -> bool {
    let mut finder = SelfFinder::default();
    finder.visit_return_type(&signature.output);

    finder.found && !matches!(signature.inputs.first(), Some(FnArg::Receiver(_)))
}

/// Whether a return type names `Self`.
#[derive(Debug, Default)]
struct SelfFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for SelfFinder {
    fn visit_ident(&mut self, node: &'ast Ident) {
        self.found |= node == "Self";
    }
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
