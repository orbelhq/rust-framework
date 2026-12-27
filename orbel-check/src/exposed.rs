use syn::visit::{self, Visit};
use syn::{
    Field, FnArg, ImplItemFn, ImplItemType, ItemConst, ItemFn, ItemImpl, ItemMod, ItemStatic, ItemType, ItemUse,
    ParenthesizedGenericArguments, PathArguments, ReturnType, Signature, Type, TypeReference, Visibility,
};

use crate::held::Finding;
use crate::outline::paths_of;
use crate::place::Place;
use crate::role::Tables;
use crate::storage::opens;
use crate::syntax::{plain, use_paths};

/// The traits whose parameter is what the type is made from.
const MAKERS: [&str; 2] = ["From", "TryFrom"];

/// Finds what a service gives of its tables to those that call it.
pub(crate) fn exposures(place: &Place<'_>, file: &syn::File) -> Vec<Finding> {
    if place.role.tables != Tables::Opens {
        return Vec::new();
    }

    let mut service = Service { place: place.clone(), is_imposed: false, found: Vec::new() };
    service.visit_file(file);

    service.found
}

struct Service<'project> {
    place: Place<'project>,
    /// Whether this is the implementation of a trait, whose parts are as visible as the trait.
    is_imposed: bool,
    found: Vec<Finding>,
}

impl Service<'_> {
    /// The name in the type of what reaches the tables.
    fn opened(&self, paths: &[Vec<String>]) -> Option<String> {
        let project = self.place.project;
        let is_open = |path: &&Vec<String>| {
            let found = project.scopes.resolved(&self.place.module, path);

            opens(&found, &project.scopes.crates) || project.leads.lead(&found).is_some()
        };

        paths.iter().find(is_open)?.last().cloned()
    }

    fn give(&mut self, name: &proc_macro2::Ident, paths: &[Vec<String>]) {
        if let Some(opened) = self.opened(paths) {
            let message = format!(
                "`{}` gives `{opened}` to those that call the service: keep it private, and answer the model",
                plain(name)
            );
            self.found.push((name.span().start().line, message));
        }
    }

    fn typed(&mut self, visibility: &Visibility, name: &proc_macro2::Ident, kind: &Type) {
        if self.is_imposed || is_visible(visibility) {
            self.give(name, &paths_of(kind));
        }
    }

    fn function(&mut self, visibility: &Visibility, signature: &Signature) {
        if self.is_imposed || is_visible(visibility) {
            self.give(&signature.ident, &given_by(signature));
        }
    }
}

const fn is_visible(visibility: &Visibility) -> bool {
    !matches!(visibility, Visibility::Inherited)
}

/// The paths of what a function gives: its answer, and what it passes to the functions that it takes or writes in a
/// place that it changes.
fn given_by(signature: &Signature) -> Vec<Vec<String>> {
    let answer = match &signature.output {
        ReturnType::Type(_, kind) => paths_of(kind),
        ReturnType::Default => Vec::new(),
    };
    let mut passed = Passed(Vec::new());
    passed.visit_generics(&signature.generics);

    for input in &signature.inputs {
        if let FnArg::Typed(input) = input {
            passed.visit_type(&input.ty);
        }
    }

    [answer, passed.0].concat()
}

struct Passed(Vec<Vec<String>>);

impl<'ast> Visit<'ast> for Passed {
    fn visit_parenthesized_generic_arguments(&mut self, node: &'ast ParenthesizedGenericArguments) {
        self.0.extend(node.inputs.iter().flat_map(|input| paths_of(&input.ty)));
    }

    fn visit_type_fn_ptr(&mut self, node: &'ast syn::TypeFnPtr) {
        self.0.extend(node.inputs.iter().flat_map(|input| paths_of(&input.ty)));
    }

    fn visit_type_reference(&mut self, node: &'ast TypeReference) {
        if node.mutability.is_some() {
            self.0.extend(paths_of(&node.elem));
        }

        visit::visit_type_reference(self, node);
    }
}

/// The paths of what a trait is implemented with, such as `AsRef<Table<User>>`.
fn taken_by(implemented: &syn::Path) -> Vec<Vec<String>> {
    let last = implemented.segments.last().filter(|last| !MAKERS.contains(&plain(&last.ident).as_str()));
    let arguments = last.into_iter().filter_map(|last| match &last.arguments {
        PathArguments::AngleBracketed(arguments) => Some(&arguments.args),
        _ => None,
    });
    let types = arguments.flatten().filter_map(|argument| match argument {
        syn::GenericArgument::Type(kind) => Some(paths_of(kind)),
        _ => None,
    });

    types.flatten().collect()
}

impl<'ast> Visit<'ast> for Service<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        self.place.module.push(plain(&node.ident));
        visit::visit_item_mod(self, node);
        self.place.module.pop();
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.function(&node.vis, &node.sig);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.function(&node.vis, &node.sig);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let implemented = node.trait_.as_ref().map(|implemented| &implemented.0);

        if let Some((path, last)) = implemented.and_then(|path| path.segments.last().map(|last| (path, last))) {
            self.give(&last.ident, &taken_by(path));
        }

        self.is_imposed = implemented.is_some();
        visit::visit_item_impl(self, node);
        self.is_imposed = false;
    }

    fn visit_impl_item_type(&mut self, node: &'ast ImplItemType) {
        self.typed(&node.vis, &node.ident, &node.ty);
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        if is_visible(&node.vis) {
            visit::visit_item_trait(self, node);
        }
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        self.give(&node.sig.ident, &given_by(&node.sig));
    }

    fn visit_field(&mut self, node: &'ast Field) {
        let line = proc_macro2::Ident::new("field", syn::spanned::Spanned::span(node));
        self.typed(&node.vis, node.ident.as_ref().unwrap_or(&line), &node.ty);
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        // The fields of a variant are as visible as the enum.
        self.is_imposed = is_visible(&node.vis);
        visit::visit_item_enum(self, node);
        self.is_imposed = false;
    }

    fn visit_item_type(&mut self, node: &'ast ItemType) {
        self.typed(&node.vis, &node.ident, &node.ty);
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        self.typed(&node.vis, &node.ident, &node.ty);
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        self.typed(&node.vis, &node.ident, &node.ty);
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        for path in use_paths(&node.tree).into_iter().filter(|_| is_visible(&node.vis)) {
            self.give(&proc_macro2::Ident::new("use", node.use_token.span), &[path]);
        }
    }
}
