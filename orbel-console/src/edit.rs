//! The changes of the code of a project, which `cargo fmt` lays out after them.

use std::ops::Range;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, ExprLit, ExprMethodCall, File, Item, ItemMod, ItemUse, Lit, Stmt, UseTree};

use crate::output::Failure;

/// A call that names a version, such as `.version(1, users::routes)`, by its places in the code.
#[derive(Debug, Clone)]
pub(crate) struct Call {
    pub(crate) version: u32,
    /// From its dot to its closing parenthesis.
    pub(crate) place: Range<usize>,
    /// What follows the number of the version.
    pub(crate) arguments: Vec<Range<usize>>,
}

/// Looks for the calls of a method.
struct Search<'a> {
    method: &'a str,
    calls: Vec<Call>,
}

/// The calls of the method whose first argument is the number of a version, in the order of the code.
pub(crate) fn calls(code: &str, method: &str) -> Result<Vec<Call>, Failure> {
    let file: File = syn::parse_str(code)?;
    let mut search = Search { method, calls: Vec::new() };
    search.visit_file(&file);
    // The last call of a chain holds the others, and is visited first.
    search.calls.sort_by_key(|call| call.place.start);

    Ok(search.calls)
}

/// Where the API that this function returns ends.
pub(crate) fn end_of(function: &str, code: &str) -> Result<Option<usize>, Failure> {
    let file: File = syn::parse_str(code)?;
    let returned = file.items.iter().find_map(|declared| match declared {
        Item::Fn(found) if found.sig.ident == function => found.block.stmts.last(),
        _ => None,
    });

    Ok(returned.filter(|last| matches!(last, Stmt::Expr(_, None))).map(|last| place(last).end))
}

impl<'ast> Visit<'ast> for Search<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == self.method {
            self.calls.extend(versioned(call));
        }

        visit::visit_expr_method_call(self, call);
    }
}

fn versioned(call: &ExprMethodCall) -> Option<Call> {
    let version = number(call.args.first()?)?;
    let place = place(&call.dot_token).start..place(call).end;

    Some(Call { version, place, arguments: call.args.iter().skip(1).map(crate::edit::place).collect() })
}

fn number(argument: &Expr) -> Option<u32> {
    let Expr::Lit(ExprLit { lit: Lit::Int(number), .. }) = argument else { return None };

    number.base10_parse().ok()
}

/// The code with one more module, declared before its first item.
pub(crate) fn declared(code: &str, module: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let first = file.items.first().map_or(code.len(), |first| place(first).start);

    Ok(inserted(code, first, &format!("mod {module};\n")))
}

/// The code with one more module in `mod database { mod seeds { ... } }`, which exports its function; none when the
/// module `database` holds no such module.
pub(crate) fn seeded(code: &str, seed: &str) -> Result<Option<String>, Failure> {
    let file: File = syn::parse_str(code)?;
    let (declared, exported) = (format!("\nmod {seed};"), format!("pub(crate) use {seed}::{seed};\n"));

    let Some(database) = module(&file.items, "database") else {
        let end = end_of_modules(&file).unwrap_or(code.len());
        let seeds = format!("\n\nmod database {{\npub(crate) mod seeds {{{declared}\n\n{exported}}}\n}}\n");

        return Ok(Some(inserted(code, end, &seeds)));
    };

    let seeds = database.content.as_ref().and_then(|(_, inside)| module(inside, "seeds")?.content.as_ref());

    Ok(seeds.map(|(braces, _)| {
        let code = inserted(code, braces.span.close().byte_range().start, &exported);

        inserted(&code, braces.span.open().byte_range().end, &declared)
    }))
}

fn end_of_modules(file: &File) -> Option<usize> {
    let last = file.items.iter().rfind(|declared| matches!(declared, Item::Mod(_)));

    last.map(|last| place(last).end)
}

fn module<'a>(declared: &'a [Item], name: &str) -> Option<&'a ItemMod> {
    declared.iter().find_map(|known| match known {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    })
}

/// The code with one more module of the crate in scope, after the others, and before those of `super`.
pub(crate) fn imported(code: &str, module: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let imports: Vec<_> =
        file.items.iter().filter_map(|declared| Some((root(declared)?, place(declared).end))).collect();
    let last = |is_met: fn(&str) -> bool| imports.iter().rfind(|(root, _)| is_met(root)).map(|(_, end)| *end);

    Ok(match (last(|root| root == "crate"), last(|root| root != "super")) {
        (Some(end), _) => inserted(code, end, &format!("\nuse crate::{module};")),
        (_, Some(end)) => inserted(code, end, &format!("\n\nuse crate::{module};")),
        _ => format!("use crate::{module};\n\n{code}"),
    })
}

/// The first name of an import: `orbel` for `use orbel::App`.
fn root(declared: &Item) -> Option<String> {
    let Item::Use(ItemUse { tree: UseTree::Path(path), .. }) = declared else { return None };

    Some(path.ident.to_string())
}

fn place(node: &impl Spanned) -> Range<usize> {
    node.span().byte_range()
}

pub(crate) fn inserted(code: &str, place: usize, addition: &str) -> String {
    let (before, after) = code.split_at(place);

    [before, addition, after].concat()
}
