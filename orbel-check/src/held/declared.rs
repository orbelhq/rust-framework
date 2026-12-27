use syn::visit::{self, Visit};
use syn::{Field, GenericParam, Generics, ItemFn, ItemImpl, ItemMod, ItemStruct, TypeParamBound, WherePredicate};

use super::Reader;
use super::value::generic;
use crate::outline::paths_of;
use crate::syntax::{names, plain};

/// Reads what a part of the code declares: the type parameters bound to a port, and the fields.
pub(super) struct Declared<'reader, 'project>(pub(super) &'reader mut Reader<'project>);

impl Declared<'_, '_> {
    fn bounds<'ast>(&mut self, name: &str, bounds: impl IntoIterator<Item = &'ast TypeParamBound>) {
        let traits = bounds.into_iter().filter_map(|bound| match bound {
            TypeParamBound::Trait(bound) => Some(names(&bound.path)),
            _ => None,
        });
        let kind = traits.collect::<Vec<_>>().iter().find_map(|path| self.0.kind_of_path(path));

        self.0.known.extend(kind.map(|kind| (generic(name), kind)));
    }
}

impl<'ast> Visit<'ast> for Declared<'_, '_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        self.0.place.module.push(plain(&node.ident));
        visit::visit_item_mod(self, node);
        self.0.place.module.pop();
    }

    fn visit_generics(&mut self, node: &'ast Generics) {
        for parameter in &node.params {
            if let GenericParam::Type(parameter) = parameter {
                self.bounds(&plain(&parameter.ident), &parameter.bounds);
            }
        }

        visit::visit_generics(self, node);
    }

    fn visit_where_predicate(&mut self, node: &'ast WherePredicate) {
        if let WherePredicate::Type(bound) = node
            && let Some([name]) = paths_of(&bound.bounded_ty).first().map(Vec::as_slice)
        {
            self.bounds(name, &bound.bounds);
        }
    }

    /// Its type parameters are those of its fields alone.
    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        visit::visit_item_struct(self, node);
        self.0.known.retain(|name, _| name.starts_with('.'));
    }

    /// What the functions declare is read with them.
    fn visit_item_fn(&mut self, _: &'ast ItemFn) {}

    fn visit_item_impl(&mut self, _: &'ast ItemImpl) {}

    fn visit_field(&mut self, node: &'ast Field) {
        let kind = self.0.kind_of(&node.ty);

        if let (Some(name), Some(kind)) = (&node.ident, kind) {
            self.0.known.insert(format!(".{}", plain(name)), kind);
        }
    }
}
