use std::ops::Range;

use syn::spanned::Spanned;
use syn::{Expr, ExprArray, ExprReference, File, Item, ItemConst};

use crate::output::Failure;
use crate::version::VERSIONS;

/// The code with one more module, declared before its first item: `cargo fmt` sorts the modules.
pub(crate) fn declared(code: &str, module: &str) -> Result<String, Failure> {
    before(code, &format!("mod {module};\n"))
}

/// The code with one more function in the list of the domains of a version, such as `V1`.
pub(crate) fn listed(code: &str, version: u32, function: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let list = domains(list(&file, version)?)?;
    let comma = if list.elems.empty_or_trailing() { "" } else { "," };

    Ok(inserted(code, place(list).end - 1, &format!("{comma}{function},")))
}

/// The code of the constant that lists the domains of a version, such as `V1`, with its place.
pub(crate) fn version(code: &str, version: u32) -> Result<(Range<usize>, &str), Failure> {
    let file: File = syn::parse_str(code)?;
    let place = place(list(&file, version)?);

    Ok((place.clone(), code.get(place).unwrap_or_default()))
}

/// The number of the last version of the code: 2 when it has the lists `V1` and `V2`.
pub(crate) fn last(code: &str) -> Result<Option<u32>, Failure> {
    let file: File = syn::parse_str(code)?;

    Ok(file.items.iter().filter_map(number).max())
}

/// The number of the version whose domains a constant lists.
fn number(declaration: &Item) -> Option<u32> {
    let Item::Const(ItemConst { ident, .. }) = declaration else { return None };

    ident.to_string().strip_prefix('V')?.parse().ok()
}

/// The code with this declaration before its first item.
fn before(code: &str, declaration: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let first = file.items.first().map_or(code.len(), |first| place(first).start);

    Ok(inserted(code, first, declaration))
}

/// The constant that lists the domains of a version.
fn list(file: &File, version: u32) -> Result<&Item, Failure> {
    let missing = || Failure::new(format!("{VERSIONS} has no list `V{version}`: start this version first."));

    file.items.iter().find(|declared| number(declared) == Some(version)).ok_or_else(missing)
}

/// The list in `&[...]`.
fn domains(list: &Item) -> Result<&ExprArray, Failure> {
    let written = if let Item::Const(ItemConst { expr, .. }) = list { referred(expr) } else { None };

    written
        .ok_or_else(|| Failure::new(format!("{VERSIONS}: write the list of a version as `&[crate::users::routes]`.")))
}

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
