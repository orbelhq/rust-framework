mod attributes;
mod rules;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use proc_macro2::LineColumn;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ConstParam, Field, ImplItemConst, ImplItemFn, ImplItemType, ItemConst, ItemEnum, ItemFn, ItemImpl,
    ItemMod, ItemStatic, ItemStruct, ItemTrait, ItemType, ItemUnion, ItemUse, Macro, PatIdent, TraitItemConst,
    TraitItemFn, TypeParam, UseGlob, UseName, UsePath, UseRename, Variant, Visibility,
};

use crate::expansion::{attributes, expressions};
use crate::layer::Place;
use crate::syntax::{is_crate_root, last_name, names, plain, use_paths};
use crate::violation::Violation;

/// The violations of the Rust file at `path`, relative to `root`.
pub(crate) fn violations(root: &Path, path: &str) -> Vec<Violation> {
    match fs::read_to_string(root.join(path)) {
        Ok(text) => check(path, &text),
        Err(error) => vec![Violation { path: path.to_owned(), line: 1, message: format!("cannot be read: {error}") }],
    }
}

/// The violations of the Rust source `text`, read from `path`.
pub(crate) fn check(path: &str, text: &str) -> Vec<Violation> {
    let mut checker = Checker::new(path);
    checker.layout(text);
    checker.target();

    match syn::parse_file(text) {
        Ok(file) => checker.visit_file(&file),
        Err(error) => checker.flag(error.span().start().line, format!("does not parse: {error}")),
    }

    checker.found
}

/// Where a file sits in its crate.
#[derive(Debug)]
struct FileKind {
    crate_root: bool,
    place: Option<Place>,
}

/// Walks a file and collects its violations.
#[derive(Debug)]
struct Checker<'path> {
    path: &'path str,
    kind: FileKind,
    trait_impl: bool,
    public_use: bool,
    /// The modules written in the file around this place.
    depth: usize,
    /// Where the attributes already read start: an expression of a macro call holds some of those of the call.
    attributes: BTreeSet<LineColumn>,
    found: Vec<Violation>,
}

impl<'path> Checker<'path> {
    fn new(path: &'path str) -> Self {
        let file = Path::new(path);

        Self {
            path,
            kind: FileKind { crate_root: is_crate_root(file), place: Place::of(file) },
            trait_impl: false,
            public_use: false,
            depth: 0,
            attributes: BTreeSet::new(),
            found: Vec::new(),
        }
    }
}

impl<'ast> Visit<'ast> for Checker<'_> {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.function(&node.sig, &node.block);
        self.declared(&node.sig.ident);
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.function(&node.sig, &node.block);
        self.constructor(&node.sig);
        self.own_name(&node.sig.ident);
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if let Some(body) = &node.default {
            self.function(&node.sig, body);
        }

        self.constructor(&node.sig);
        self.name(&node.sig.ident);
        visit::visit_trait_item_fn(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let outer = self.trait_impl;
        self.trait_impl = node.trait_.is_some();
        visit::visit_item_impl(self, node);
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
        if !self.kind.crate_root && !matches!(node.vis, Visibility::Inherited) {
            let message = format!("module `{}` is public below the crate root: re-export its façade", node.ident);
            self.flag(node.ident.span().start().line, message);
        }

        self.name(&node.ident);
        self.depth += 1;
        visit::visit_item_mod(self, node);
        self.depth -= 1;
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        self.public_use = !matches!(node.vis, Visibility::Inherited);

        for path in use_paths(&node.tree) {
            self.facade_import(&path, node.use_token.span.start().line);
            self.core_name(&path, node.use_token.span.start().line);
        }

        visit::visit_item_use(self, node);
        self.public_use = false;
    }

    fn visit_use_glob(&mut self, node: &'ast UseGlob) {
        if self.public_use {
            let message = String::from("a public glob re-export: a façade names each item it exports");
            self.flag(node.star_token.span.start().line, message);
        }
    }

    fn visit_use_path(&mut self, node: &'ast UsePath) {
        self.outer_layer(&node.ident);
        visit::visit_use_path(self, node);
    }

    fn visit_use_name(&mut self, node: &'ast UseName) {
        self.outer_layer(&node.ident);
        self.opaque(&plain(&node.ident), node.ident.span().start().line);
    }

    fn visit_use_rename(&mut self, node: &'ast UseRename) {
        self.outer_layer(&node.ident);
        self.opaque(&plain(&node.ident), node.ident.span().start().line);
        self.name(&node.rename);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        // A name alone is one of the file, such as a variable.
        for segment in node.segments.iter().filter(|_| node.segments.len() > 1) {
            self.outer_layer(&segment.ident);
        }

        self.facade_path(&names(node), node.span().start().line);
        self.core_name(&names(node), node.span().start().line);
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

        for attribute in attributes(node.tokens.clone()) {
            self.visit_attribute(&attribute);
        }

        for expression in expressions(node.tokens.clone()) {
            self.visit_expr(&expression);
        }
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
        visit::visit_item_struct(self, node);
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
mod tests;
