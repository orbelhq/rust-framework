use std::ops::Range;

use syn::spanned::Spanned;
use syn::{Expr, File, Item, ItemFn, Stmt};

use crate::output::Failure;

/// The code with one more module, declared before its first item: `cargo fmt` sorts the modules.
pub(crate) fn declared(code: &str, module: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let first = file.items.first().map_or(code.len(), |first| place(first).start);

    Ok(inserted(code, first, &format!("mod {module};\n")))
}

/// The code of a version whose function `routes` also gives the routes of the addition.
pub(crate) fn merged(code: &str, addition: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let router = file.items.iter().find_map(routes_of).and_then(answer);
    let router = router.ok_or_else(|| Failure::new("No function `routes` that ends with its router."))?;

    Ok(inserted(code, place(router).end, &format!("\n.merge({addition})")))
}

fn routes_of(declaration: &Item) -> Option<&ItemFn> {
    let Item::Fn(function) = declaration else { return None };

    (function.sig.ident == "routes").then_some(function)
}

/// The expression whose value the function gives back.
fn answer(function: &ItemFn) -> Option<&Expr> {
    let Some(Stmt::Expr(answer, None)) = function.block.stmts.last() else { return None };

    Some(answer)
}

fn place(node: &impl Spanned) -> Range<usize> {
    node.span().byte_range()
}

pub(crate) fn inserted(code: &str, place: usize, addition: &str) -> String {
    let (before, after) = code.split_at(place);

    [before, addition, after].concat()
}
