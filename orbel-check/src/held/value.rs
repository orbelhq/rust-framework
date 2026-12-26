use syn::visit::Visit;
use syn::{Block, Expr, ExprField, Pat, Stmt};

use crate::syntax::plain;

/// The key of a type parameter: a variable may have its name.
pub(super) fn generic(name: &str) -> String {
    format!("<{name}>")
}

/// The key of a field, that a value of any type has.
pub(super) fn member(field: &ExprField) -> String {
    match &field.member {
        syn::Member::Named(name) => format!(".{}", plain(name)),
        syn::Member::Unnamed(index) => format!(".{}", index.index),
    }
}

/// Tells whether the value is `self`, whose fields are read by their names.
pub(super) fn is_part(value: &Expr) -> bool {
    matches!(value, Expr::Path(path) if path.path.is_ident("self"))
}

pub(super) fn is_project(path: &[String]) -> bool {
    path.first().is_some_and(|first| first == "crate")
}

pub(super) fn bound_name(pattern: &Pat) -> Option<String> {
    match pattern {
        Pat::Ident(name) => Some(plain(&name.ident)),
        Pat::Type(typed) => bound_name(&typed.pat),
        _ => None,
    }
}

/// The expressions whose value is that of this one, or a part of it.
pub(super) fn parts(value: &Expr) -> Vec<&Expr> {
    match value {
        Expr::Array(array) => array.elems.iter().collect(),
        Expr::Tuple(tuple) => tuple.elems.iter().collect(),
        Expr::Index(index) => vec![&index.expr],
        other => wrapped(other).map_or_else(|| ends(other), |value| vec![value]),
    }
}

fn wrapped(value: &Expr) -> Option<&Expr> {
    match value {
        Expr::Paren(paren) => Some(&paren.expr),
        Expr::Reference(reference) => Some(&reference.expr),
        other => waited(other),
    }
}

fn waited(value: &Expr) -> Option<&Expr> {
    match value {
        Expr::Await(awaited) => Some(&awaited.base),
        Expr::Try(tried) => Some(&tried.expr),
        Expr::Unary(unary) => Some(&unary.expr),
        _ => None,
    }
}

/// The last expressions of the blocks that give the value.
fn ends(value: &Expr) -> Vec<&Expr> {
    match value {
        Expr::If(either) => {
            let other = either.else_branch.as_ref().map(|(_, other)| &**other);

            end(&either.then_branch).into_iter().chain(other).collect()
        }
        Expr::Match(matched) => matched.arms.iter().map(|arm| &*arm.body).collect(),
        other => block(other).and_then(end).into_iter().collect(),
    }
}

const fn block(value: &Expr) -> Option<&Block> {
    match value {
        Expr::Async(node) => Some(&node.block),
        Expr::Block(node) => Some(&node.block),
        Expr::Unsafe(node) => Some(&node.block),
        _ => None,
    }
}

fn end(block: &Block) -> Option<&Expr> {
    match block.stmts.last()? {
        Stmt::Expr(value, None) => Some(value),
        _ => None,
    }
}

/// The names that a pattern binds.
pub(super) fn bound_names(pattern: &Pat) -> Vec<String> {
    let mut bound = Bound(Vec::new());
    bound.visit_pat(pattern);

    bound.0
}

struct Bound(Vec<String>);

impl<'ast> Visit<'ast> for Bound {
    fn visit_pat_ident(&mut self, node: &'ast syn::PatIdent) {
        self.0.push(plain(&node.ident));
    }
}
