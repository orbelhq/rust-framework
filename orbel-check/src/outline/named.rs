use std::collections::BTreeSet;

use proc_macro2::Ident;
use syn::visit::{self, Visit};
use syn::{ImplItem, Item, ItemImpl, ItemTrait, ReturnType, Signature, TraitItem, Type, TypeParamBound};

use crate::syntax::{last_name, names, plain};

pub(super) fn declared_name(node: &Item) -> Option<&Ident> {
    match node {
        Item::Fn(declared) => Some(&declared.sig.ident),
        Item::Macro(declared) => declared.ident.as_ref(),
        Item::Trait(declared) => Some(&declared.ident),
        other => declared_value(other).or_else(|| declared_type(other)),
    }
}

const fn declared_value(node: &Item) -> Option<&Ident> {
    match node {
        Item::Const(declared) => Some(&declared.ident),
        Item::Static(declared) => Some(&declared.ident),
        _ => None,
    }
}

const fn declared_type(node: &Item) -> Option<&Ident> {
    match node {
        Item::Enum(declared) => Some(&declared.ident),
        Item::Struct(declared) => Some(&declared.ident),
        Item::Type(declared) => Some(&declared.ident),
        Item::Union(declared) => Some(&declared.ident),
        _ => None,
    }
}

pub(super) fn methods_of(node: &ItemTrait) -> BTreeSet<String> {
    let methods = node.items.iter().filter_map(|part| match part {
        TraitItem::Fn(method) => Some(plain(&method.sig.ident)),
        _ => None,
    });

    methods.collect()
}

pub(super) fn above(node: &ItemTrait) -> Vec<Vec<String>> {
    let traits = node.supertraits.iter().filter_map(|bound| match bound {
        TypeParamBound::Trait(bound) => Some(names(&bound.path)),
        _ => None,
    });

    traits.collect()
}

/// The methods that take the value and give it back, to set it.
pub(super) fn builders(node: &ItemImpl) -> BTreeSet<String> {
    let own = last_of(&node.self_ty);
    let methods = node.items.iter().filter_map(method);
    let builders =
        methods.filter(|method| gives(&method.output).is_some_and(|name| name == "Self" || Some(name) == own));

    builders.map(|method| plain(&method.ident)).collect()
}

const fn method(part: &ImplItem) -> Option<&Signature> {
    match part {
        ImplItem::Fn(method) => Some(&method.sig),
        _ => None,
    }
}

/// The name of the type that a function answers.
fn gives(output: &ReturnType) -> Option<String> {
    match output {
        ReturnType::Type(_, kind) => last_of(kind),
        ReturnType::Default => None,
    }
}

fn last_of(kind: &Type) -> Option<String> {
    match kind {
        Type::Path(path) => Some(last_name(&path.path)),
        _ => None,
    }
}

pub(super) fn answer(output: &ReturnType) -> Vec<Vec<String>> {
    match output {
        ReturnType::Type(_, kind) => paths_of(kind),
        ReturnType::Default => Vec::new(),
    }
}

/// The paths that a type names, the outer one first.
pub(crate) fn paths_of(kind: &Type) -> Vec<Vec<String>> {
    let mut named = Named(Vec::new());
    named.visit_type(kind);

    named.0
}

/// The paths of a part of the code.
struct Named(Vec<Vec<String>>);

impl<'ast> Visit<'ast> for Named {
    fn visit_path(&mut self, node: &'ast syn::Path) {
        self.0.push(names(node));
        visit::visit_path(self, node);
    }
}
