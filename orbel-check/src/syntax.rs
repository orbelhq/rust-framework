use std::path::Path;

use proc_macro2::{Ident, TokenTree};
use syn::visit::Visit;
use syn::{FnArg, Meta, Signature};

/// Files that start a crate inside `src/`, with the files of `src/bin/`.
const ROOT_FILES: [&str; 2] = ["src/lib.rs", "src/main.rs"];

/// A file that starts a crate: outside `src/`, or `src/lib.rs`, `src/main.rs` or a file of `src/bin/`.
pub(crate) fn is_crate_root(file: &Path) -> bool {
    let inside_src = file.components().any(|part| part.as_os_str() == "src");
    let root_file = ROOT_FILES.iter().any(|root| file.ends_with(root));

    !inside_src || root_file || file.parent().is_some_and(|folder| folder.ends_with("src/bin"))
}

/// A file of the application layer of a domain: `application.rs` or a file under `application/`.
pub(crate) fn is_application_layer(file: &Path) -> bool {
    file.components().any(|part| part.as_os_str() == "application" || part.as_os_str() == "application.rs")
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

/// The name of an attribute, followed by the words of a `cfg_attr`, which may hold a hidden `allow`.
pub(crate) fn attribute_words(meta: &Meta) -> Vec<String> {
    let name = last_name(meta.path());
    let hidden = match meta {
        Meta::List(list) if name == "cfg_attr" => list.tokens.clone().into_iter().filter_map(word).collect(),
        _ => Vec::new(),
    };

    std::iter::once(name).chain(hidden).collect()
}

/// The last name of a path: `allow` for `clippy::allow`.
pub(crate) fn last_name(path: &syn::Path) -> String {
    path.segments.last().map(|segment| segment.ident.to_string()).unwrap_or_default()
}

/// The word of a token, if it is one.
fn word(token: TokenTree) -> Option<String> {
    match token {
        TokenTree::Ident(ident) => Some(ident.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{is_application_layer, is_crate_root};

    #[test]
    fn knows_the_files_that_start_a_crate() {
        for root in ["src/lib.rs", "xtask/src/main.rs", "src/bin/serve.rs", "tests/cli.rs", "build.rs"] {
            assert!(is_crate_root(Path::new(root)), "{root}");
        }

        assert!(!is_crate_root(Path::new("src/users.rs")));
        assert!(!is_crate_root(Path::new("orbel/src/http/router.rs")));
    }

    #[test]
    fn knows_the_files_of_the_application_layer() {
        assert!(is_application_layer(Path::new("src/users/application.rs")));
        assert!(is_application_layer(Path::new("src/users/application/service.rs")));
        assert!(!is_application_layer(Path::new("src/users/interface.rs")));
    }
}
