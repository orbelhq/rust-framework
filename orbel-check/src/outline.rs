mod named;

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::Ident;
use syn::visit::{self, Visit};
use syn::{ExprMethodCall, Item, ItemExternCrate, ItemImpl, ItemMacro, ItemMod, ItemUse, Macro, PatIdent};

use crate::expansion::expressions;
use crate::macros::rules;
use crate::scope::Scope;
use crate::syntax::{imports, is_storage_call, names, plain};
use named::{above, answer, builders, declared_name, methods_of};

pub(crate) use named::paths_of;

/// What an item is, where the rules tell them apart.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sort {
    Implementation,
    Macro,
    Trait,
    #[default]
    Other,
}

/// An item of the project, with what its code names.
#[derive(Debug, Default)]
pub(crate) struct Unit {
    /// The module that declares it.
    pub(crate) module: Vec<String>,
    /// Its name, that of its type for an implementation.
    pub(crate) name: Vec<String>,
    pub(crate) sort: Sort,
    /// The trait that it implements.
    pub(crate) implemented: Option<Vec<String>>,
    /// The paths that it names, as its module writes them.
    pub(crate) uses: BTreeSet<Vec<String>>,
    /// Whether it asks the application for its storage.
    pub(crate) asks_storage: bool,
    /// The methods of a trait, or those of an implementation that give back the same type, such as `with_limit`.
    pub(crate) methods: BTreeSet<String>,
    /// The traits that a trait asks for.
    pub(crate) above: Vec<Vec<String>>,
    /// What a function answers.
    pub(crate) answer: Vec<Vec<String>>,
    /// Names of its variables, which hide an item of the module.
    variables: BTreeSet<String>,
}

/// The modules and the items of a file.
#[derive(Debug, Default)]
pub(crate) struct Outline {
    pub(crate) scopes: BTreeMap<Vec<String>, Scope>,
    pub(crate) units: Vec<Unit>,
    module: Vec<String>,
    /// The items around this place, whose code this is.
    around: Vec<Unit>,
}

impl Outline {
    /// Reads the file of this module.
    pub(crate) fn of(module: &[String], file: &syn::File) -> Self {
        let mut outline = Self { module: module.to_vec(), ..Self::default() };
        outline.scope();
        outline.visit_file(file);

        outline
    }

    fn scope(&mut self) -> &mut Scope {
        self.scopes.entry(self.module.clone()).or_default()
    }

    fn within(&mut self, unit: Unit, read: impl FnOnce(&mut Self)) {
        self.around.push(Unit { module: self.module.clone(), ..unit });
        read(self);
        let read = self.around.pop().map(Unit::without_variables);
        self.units.extend(read);
    }

    fn used(&mut self, path: Vec<String>) {
        if let Some(unit) = self.around.last_mut() {
            unit.uses.insert(path);
        }
    }

    fn declared(&mut self, name: &Ident) -> Unit {
        self.scope().own.insert(plain(name));

        Unit { name: vec![plain(name)], ..Unit::default() }
    }
}

impl Unit {
    /// A name alone is that of a variable before that of an item.
    fn without_variables(mut self) -> Self {
        let Self { uses, variables, .. } = &mut self;
        uses.retain(|path| !matches!(path.as_slice(), [name] if variables.contains(name)));

        self
    }
}

impl<'ast> Visit<'ast> for Outline {
    fn visit_item(&mut self, node: &'ast Item) {
        let Some(name) = declared_name(node) else { return visit::visit_item(self, node) };
        let mut unit = self.declared(name);

        match node {
            Item::Macro(_) => unit.sort = Sort::Macro,
            Item::Fn(function) => unit.answer = answer(&function.sig.output),
            Item::Trait(declared) => {
                unit = Unit { sort: Sort::Trait, methods: methods_of(declared), above: above(declared), ..unit };
            }
            _ => {}
        }

        self.within(unit, |outline| visit::visit_item(outline, node));
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let unit = Unit {
            name: paths_of(&node.self_ty).into_iter().next().unwrap_or_default(),
            implemented: node.trait_.as_ref().map(|implemented| names(&implemented.0)),
            sort: Sort::Implementation,
            methods: builders(node),
            ..Unit::default()
        };

        self.within(unit, |outline| visit::visit_item_impl(outline, node));
    }

    fn visit_item_macro(&mut self, node: &'ast ItemMacro) {
        for rule in rules(node.mac.tokens.clone()).into_iter().flatten() {
            self.visit_block(&rule.body);
        }
    }

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        self.scope().own.insert(plain(&node.ident));

        if node.content.is_some() {
            self.module.push(plain(&node.ident));
            self.scope();
            visit::visit_item_mod(self, node);
            self.module.pop();
        }
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        for (name, path) in imports(&node.tree) {
            if name == "*" {
                self.scope().globs.push(path);
            } else if name == "_" {
                // Several imports may have this name, and a glob brings them all.
                self.scope().imports.insert(path.join("::"), path);
            } else {
                self.scope().imports.insert(name, path);
            }
        }
    }

    fn visit_item_extern_crate(&mut self, node: &'ast ItemExternCrate) {
        let name = node.rename.as_ref().map_or(&node.ident, |(_, name)| name);
        self.scope().imports.insert(plain(name), vec![plain(&node.ident)]);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        self.used(names(node));
        visit::visit_path(self, node);
    }

    fn visit_pat_ident(&mut self, node: &'ast PatIdent) {
        if let Some(unit) = self.around.last_mut() {
            unit.variables.insert(plain(&node.ident));
        }

        visit::visit_pat_ident(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if let Some(unit) = self.around.last_mut() {
            unit.asks_storage |= is_storage_call(node);
        }

        visit::visit_expr_method_call(self, node);
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        self.used(names(&node.path));

        for expression in expressions(node.tokens.clone()) {
            self.visit_expr(&expression);
        }
    }
}
