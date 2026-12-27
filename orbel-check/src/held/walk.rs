use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Expr, ExprAssign, ExprCall, ExprClosure, ExprField, ExprForLoop, ExprLet, ExprMatch, ExprMethodCall, ExprStruct,
    ImplItemFn, ItemFn, ItemImpl, ItemMod, ItemTrait, Local, Macro, Pat, PatType, TraitItemFn,
};

use super::declared::Declared;
use super::value::is_part;
use super::{Kind, Reader, given_message, port_message};
use crate::expansion::expressions;
use crate::syntax::{names, plain};

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        self.place.module.push(plain(&node.ident));
        visit::visit_item_mod(self, node);
        self.place.module.pop();
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.function(|reader| {
            Declared(reader).visit_generics(&node.sig.generics);
            visit::visit_item_fn(reader, node);
        });
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.function(|reader| {
            Declared(reader).visit_generics(&node.sig.generics);
            visit::visit_impl_item_fn(reader, node);
        });
    }

    /// The type of `self` may be a port itself.
    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        self.function(|reader| {
            Declared(reader).visit_generics(&node.generics);
            reader.own(reader.kind_of(&node.self_ty));
            visit::visit_item_impl(reader, node);
        });
    }

    /// So may be that of the trait, which asks for a port.
    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        self.function(|reader| {
            reader.own(reader.kind_of_path(&[plain(&node.ident)]));
            visit::visit_item_trait(reader, node);
        });
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        self.function(|reader| {
            Declared(reader).visit_generics(&node.sig.generics);
            visit::visit_trait_item_fn(reader, node);
        });
    }

    /// A parameter, or a variable with its type.
    fn visit_pat_type(&mut self, node: &'ast PatType) {
        let kind = self.kind_of(&node.ty);
        self.bind(&node.pat, kind);
        visit::visit_pat_type(self, node);
    }

    fn visit_local(&mut self, node: &'ast Local) {
        visit::visit_local(self, node);
        let Some(value) = &node.init else { return };
        let kind = self.held(&value.expr);

        if kind.is_some() || !matches!(node.pat, Pat::Type(_)) {
            self.bind(&node.pat, kind);
        }
    }

    fn visit_expr_assign(&mut self, node: &'ast ExprAssign) {
        visit::visit_expr_assign(self, node);

        if let (Expr::Path(name), Some(kind)) = (&*node.left, self.held(&node.right)) {
            self.known.insert(names(&name.path).join("::"), kind);
        }
    }

    fn visit_expr_match(&mut self, node: &'ast ExprMatch) {
        let kind = self.held(&node.expr);
        node.arms.iter().for_each(|arm| self.bind(&arm.pat, kind.clone()));
        visit::visit_expr_match(self, node);
    }

    fn visit_expr_let(&mut self, node: &'ast ExprLet) {
        let kind = self.held(&node.expr);
        self.bind(&node.pat, kind);
        visit::visit_expr_let(self, node);
    }

    fn visit_expr_for_loop(&mut self, node: &'ast ExprForLoop) {
        let kind = self.held(&node.expr);
        self.bind(&node.pat, kind);
        visit::visit_expr_for_loop(self, node);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if self.held(&node.body) == Some(Kind::Storage) {
            self.flag(node, given_message());
        }

        visit::visit_expr_closure(self, node);
    }

    fn visit_expr_field(&mut self, node: &'ast ExprField) {
        if matches!(self.held(&node.base), Some(Kind::Storage | Kind::Opener(_))) && !is_part(&node.base) {
            self.flag(node, given_message());
        }

        visit::visit_expr_field(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        let gives = node.args.iter().any(|argument| self.held(argument) == Some(Kind::Storage));

        if gives && !self.takes_storage(&node.func) {
            self.flag(node, given_message());
        }

        self.function(|reader| {
            reader.passed(&node.args.iter().collect::<Vec<_>>(), &node.args);
            visit::visit_expr_call(reader, node);
        });
    }

    /// `Held { storage: app.storage() }`, which gives it to those that read the field.
    fn visit_expr_struct(&mut self, node: &'ast ExprStruct) {
        for field in &node.fields {
            if self.held(&field.expr) == Some(Kind::Storage) {
                self.flag(field, given_message());
            }
        }

        visit::visit_expr_struct(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        self.called(node);
        self.function(|reader| {
            let from: Vec<&Expr> = std::iter::once(&*node.receiver).chain(&node.args).collect();
            reader.passed(&from, &node.args);
            visit::visit_expr_method_call(reader, node);
        });
    }

    /// `Orders::find(&orders, id)`, `O::find` or `<O>::find`.
    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        let path = names(&node.path);
        let owner = node.qself.as_ref().and_then(|owner| self.kind_of(&owner.ty));
        let owner = owner.or_else(|| self.kind_of_path(path.split_last().map(|(_, owner)| owner)?));

        if let (Some(Kind::Port(methods)), Some(method)) = (owner, path.last()) {
            self.found.extend(methods.contains(method).then(|| (node.span().start().line, port_message(method))));
        }

        visit::visit_expr_path(self, node);
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        for expression in expressions(node.tokens.clone()) {
            self.visit_expr(&expression);
        }
    }
}
