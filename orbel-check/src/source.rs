mod attributes;
mod rules;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use proc_macro2::LineColumn;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ConstParam, ExprMethodCall, Field, ImplItemConst, ImplItemFn, ImplItemType, ItemConst, ItemEnum, ItemFn,
    ItemImpl, ItemMacro, ItemMod, ItemStatic, ItemStruct, ItemTrait, ItemType, ItemUnion, ItemUse, Macro, PatIdent,
    TraitItemConst, TraitItemFn, TypeParam, UseGlob, UseName, UseRename, Variant, Visibility,
};

use crate::expansion::{attributes, expressions};
use crate::outline::paths_of;
use crate::place::Place;
use crate::project::Project;
use crate::syntax::{is_crate_root, is_storage_call, last_name, names, plain, use_paths};
use crate::violation::Violation;

/// The violations of the Rust file at `path`, relative to `root`.
pub(crate) fn violations(root: &Path, project: &Project, path: &str) -> Vec<Violation> {
    match fs::read_to_string(root.join(path)) {
        Ok(text) => check(path, Place::of(project, path), &text),
        Err(error) => vec![Violation { path: path.to_owned(), line: 1, message: format!("cannot be read: {error}") }],
    }
}

/// The violations of the Rust source `text`, read from `path`, at its place in the project.
fn check(path: &str, place: Option<Place<'_>>, text: &str) -> Vec<Violation> {
    let mut checker = Checker::new(path, place);
    checker.layout(text);
    checker.target();
    checker.folder();

    match syn::parse_file(text) {
        Ok(file) => checker.file(&file),
        Err(error) => checker.flag(error.span().start().line, format!("does not parse: {error}")),
    }

    checker.found
}

/// Walks a file and collects its violations.
#[derive(Debug)]
struct Checker<'path, 'project> {
    path: &'path str,
    is_crate_root: bool,
    place: Option<Place<'project>>,
    trait_impl: bool,
    public_use: bool,
    /// Where the attributes already read start: an expression of a macro call holds some of those of the call.
    attributes: BTreeSet<LineColumn>,
    found: Vec<Violation>,
}

impl<'path, 'project> Checker<'path, 'project> {
    fn new(path: &'path str, place: Option<Place<'project>>) -> Self {
        Self {
            path,
            is_crate_root: is_crate_root(Path::new(path)),
            place,
            trait_impl: false,
            public_use: false,
            attributes: BTreeSet::new(),
            found: Vec::new(),
        }
    }
}

impl<'ast> Visit<'ast> for Checker<'_, '_> {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.function(&node.sig, &node.block);
        self.parameters(&node.sig);
        self.declared(&node.sig.ident);
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.function(&node.sig, &node.block);
        self.parameters(&node.sig);
        self.own_name(&node.sig.ident);
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if let Some(body) = &node.default {
            self.function(&node.sig, body);
        }

        self.parameters(&node.sig);
        self.name(&node.sig.ident);
        visit::visit_trait_item_fn(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let outer = self.trait_impl;
        self.trait_impl = node.trait_.is_some();
        self.twin(&node.attrs, node.items.is_empty());
        self.of_type(&paths_of(&node.self_ty), |checker| visit::visit_item_impl(checker, node));
        self.trait_impl = outer;
    }

    fn visit_impl_item_const(&mut self, node: &'ast ImplItemConst) {
        self.own_name(&node.ident);
        self.value(&node.ident, &node.expr);
        visit::visit_impl_item_const(self, node);
    }

    fn visit_trait_item_const(&mut self, node: &'ast TraitItemConst) {
        self.name(&node.ident);

        if let Some((_, value)) = &node.default {
            self.value(&node.ident, value);
        }

        visit::visit_trait_item_const(self, node);
    }

    fn visit_impl_item_type(&mut self, node: &'ast ImplItemType) {
        self.own_name(&node.ident);
        visit::visit_impl_item_type(self, node);
    }

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !self.is_crate_root && !matches!(node.vis, Visibility::Inherited) {
            let message =
                format!("module `{}` is public below the crate root: re-export what the others use", node.ident);
            self.flag(node.ident.span().start().line, message);
        }

        self.name(&node.ident);
        self.within(&node.ident, |checker| visit::visit_item_mod(checker, node));
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        self.public_use = !matches!(node.vis, Visibility::Inherited);

        for path in use_paths(&node.tree) {
            self.used(&path, node.use_token.span.start().line);
        }

        visit::visit_item_use(self, node);
        self.public_use = false;
    }

    fn visit_use_glob(&mut self, node: &'ast UseGlob) {
        if self.public_use {
            let message = String::from("a public glob re-export: name each item that the module exports");
            self.flag(node.star_token.span.start().line, message);
        }
    }

    fn visit_use_name(&mut self, node: &'ast UseName) {
        self.opaque(&plain(&node.ident), node.ident.span().start().line);
    }

    fn visit_use_rename(&mut self, node: &'ast UseRename) {
        self.opaque(&plain(&node.ident), node.ident.span().start().line);
        self.name(&node.rename);
    }

    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        // `<App>::storage`.
        if node.qself.is_some() && last_name(&node.path) == "storage" {
            self.named_storage(node.span().start().line);
        }

        visit::visit_expr_path(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        // A name alone is one of the file, such as a variable.
        if node.segments.len() > 1 {
            self.used(&names(node), node.span().start().line);
        } else {
            self.used_name(&names(node), node.span().start().line);
        }

        visit::visit_path(self, node);
    }

    fn visit_attribute(&mut self, node: &'ast Attribute) {
        let start = node.pound_token.span.start();

        if self.attributes.insert(start) {
            self.attribute(node, start.line);
        }
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        self.visit_path(&node.path);

        self.opaque(&last_name(&node.path), node.bang_token.span.start().line);
        self.expanded(&last_name(&node.path), node.bang_token.span.start().line);

        for attribute in attributes(node.tokens.clone()) {
            self.visit_attribute(&attribute);
        }

        for expression in expressions(node.tokens.clone()) {
            self.visit_expr(&expression);
        }
    }

    fn visit_item_macro(&mut self, node: &'ast ItemMacro) {
        let Some(rules) = self.macro_rules(node) else { return visit::visit_item_macro(self, node) };
        node.attrs.iter().for_each(|attribute| self.visit_attribute(attribute));

        for rule in &rules {
            self.visit_block(&rule.body);
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if is_storage_call(node) {
            self.asked(node.method.span().start().line);
        }

        visit::visit_expr_method_call(self, node);
    }

    fn visit_pat_ident(&mut self, node: &'ast PatIdent) {
        self.name(&node.ident);
        visit::visit_pat_ident(self, node);
    }

    fn visit_field(&mut self, node: &'ast Field) {
        if let Some(ident) = &node.ident {
            self.name(ident);
        }

        visit::visit_field(self, node);
    }

    fn visit_variant(&mut self, node: &'ast Variant) {
        self.name(&node.ident);
        visit::visit_variant(self, node);
    }

    fn visit_type_param(&mut self, node: &'ast TypeParam) {
        self.name(&node.ident);
        visit::visit_type_param(self, node);
    }

    fn visit_const_param(&mut self, node: &'ast ConstParam) {
        self.name(&node.ident);
        visit::visit_const_param(self, node);
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        self.declared(&node.ident);
        self.of_type(&[vec![plain(&node.ident)]], |checker| visit::visit_item_struct(checker, node));
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        self.declared(&node.ident);
        visit::visit_item_enum(self, node);
    }

    fn visit_item_union(&mut self, node: &'ast ItemUnion) {
        self.declared(&node.ident);
        visit::visit_item_union(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        self.declared(&node.ident);
        self.twin(&node.attrs, node.items.is_empty());
        visit::visit_item_trait(self, node);
    }

    fn visit_item_type(&mut self, node: &'ast ItemType) {
        self.declared(&node.ident);
        visit::visit_item_type(self, node);
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        self.declared(&node.ident);
        self.value(&node.ident, &node.expr);
        visit::visit_item_const(self, node);
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        self.declared(&node.ident);
        self.value(&node.ident, &node.expr);
        visit::visit_item_static(self, node);
    }
}

#[cfg(test)]
mod role_tests;
#[cfg(test)]
mod shop_tests;
#[cfg(test)]
mod tests;
