use std::ops::Range;

use syn::spanned::Spanned;
use syn::{Expr, ExprArray, ExprReference, File, Item, ItemConst};

use crate::output::Failure;

/// The code with one more module, declared before its first item: `cargo fmt` sorts the modules.
pub(crate) fn declared(code: &str, module: &str) -> Result<String, Failure> {
    before(code, &format!("mod {module};\n"))
}

/// The code of a version with the routes of one more domain: their function at the end of the file, its name at the end
/// of the list.
pub(crate) fn served(code: &str, module: &str, routes: &str) -> Result<String, Failure> {
    let function = format!("{module}_routes");
    let listed = listed(&(code.to_owned() + routes), &function)?;

    unique(&listed, &function)?;
    before(&listed, &format!("use crate::{module};\n"))
}

/// The code with one more function in its list of domains.
fn listed(code: &str, function: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let list = file.items.iter().find_map(domains);
    let list = list.ok_or_else(|| Failure::new("No constant `DOMAINS` that lists the routes of the domains."))?;
    let comma = if list.elems.empty_or_trailing() { "" } else { "," };

    Ok(inserted(code, place(list).end - 1, &format!("{comma}{function},")))
}

/// Refuses a version where the function was there before.
fn unique(code: &str, function: &str) -> Result<(), Failure> {
    let file: File = syn::parse_str(code)?;
    let named = |declaration: &&Item| matches!(declaration, Item::Fn(known) if known.sig.ident == function);

    if file.items.iter().filter(named).count() > 1 {
        return Err(Failure::new(format!("The version has `{function}` already.")));
    }

    Ok(())
}

/// The code with this declaration before its first item.
fn before(code: &str, declaration: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let first = file.items.first().map_or(code.len(), |first| place(first).start);

    Ok(inserted(code, first, declaration))
}

/// The list of the constant `DOMAINS`.
fn domains(declaration: &Item) -> Option<&ExprArray> {
    let Item::Const(ItemConst { ident, expr, .. }) = declaration else { return None };

    if ident == "DOMAINS" { referred(expr) } else { None }
}

/// The list in `&[...]`.
fn referred(code: &Expr) -> Option<&ExprArray> {
    let Expr::Reference(ExprReference { expr, .. }) = code else { return None };
    let Expr::Array(list) = expr.as_ref() else { return None };

    Some(list)
}

fn place(node: &impl Spanned) -> Range<usize> {
    node.span().byte_range()
}

pub(crate) fn inserted(code: &str, place: usize, addition: &str) -> String {
    let (before, after) = code.split_at(place);

    [before, addition, after].concat()
}
