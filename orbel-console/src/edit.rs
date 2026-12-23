//! The changes of the code of a project, which `cargo fmt` lays out after them.

use std::ops::Range;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, ExprCall, ExprLit, ExprMethodCall, File, Item, Lit, UseTree};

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

/// Looks for the calls of a method, and for the end of the declaration of the API, `App::new(config)...`.
struct Search<'a> {
    method: &'a str,
    calls: Vec<Call>,
    end: Option<usize>,
}

fn search<'a>(code: &str, method: &'a str) -> Result<Search<'a>, Failure> {
    let file: File = syn::parse_str(code)?;
    let mut search = Search { method, calls: Vec::new(), end: None };
    search.visit_file(&file);
    // The last call of a chain holds the others, and is visited first.
    search.calls.sort_by_key(|call| call.place.start);

    Ok(search)
}

/// The calls of the method whose first argument is the number of a version, in the order of the code.
pub(crate) fn calls(code: &str, method: &str) -> Result<Vec<Call>, Failure> {
    Ok(search(code, method)?.calls)
}

/// Where the declaration of the API ends.
pub(crate) fn end_of_app(code: &str) -> Result<Option<usize>, Failure> {
    Ok(search(code, "")?.end)
}

impl<'ast> Visit<'ast> for Search<'_> {
    fn visit_expr(&mut self, expression: &'ast Expr) {
        if self.end.is_none() && is_app(expression) {
            self.end = Some(place(expression).end);
        }

        visit::visit_expr(self, expression);
    }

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

/// Tells whether the expression is `App::new(config)`, or calls on it.
fn is_app(expression: &Expr) -> bool {
    match expression {
        Expr::MethodCall(call) => is_app(&call.receiver),
        Expr::Call(call) => is_new(call),
        _ => false,
    }
}

fn is_new(ExprCall { func, .. }: &ExprCall) -> bool {
    let Expr::Path(path) = func.as_ref() else { return false };
    let names: Vec<String> = path.path.segments.iter().map(|segment| segment.ident.to_string()).collect();

    names.ends_with(&[String::from("App"), String::from("new")])
}

/// The code with one more module, declared before its first item.
pub(crate) fn declared(code: &str, module: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let first = file.items.first().map_or(code.len(), |first| place(first).start);

    Ok(inserted(code, first, &format!("mod {module};\n")))
}

/// The code with one more module of the crate in scope, after the others.
pub(crate) fn imported(code: &str, module: &str) -> Result<String, Failure> {
    let file: File = syn::parse_str(code)?;
    let last =
        |is_met: fn(&Item) -> bool| file.items.iter().rfind(|declared| is_met(declared)).map(|found| place(found).end);

    Ok(match (last(is_of_crate), last(|declared| matches!(declared, Item::Use(_)))) {
        (Some(end), _) => inserted(code, end, &format!("\nuse crate::{module};")),
        (_, Some(end)) => inserted(code, end, &format!("\n\nuse crate::{module};")),
        _ => format!("use crate::{module};\n\n{code}"),
    })
}

fn is_of_crate(declared: &Item) -> bool {
    let Item::Use(import) = declared else { return false };

    matches!(&import.tree, UseTree::Path(path) if path.ident == "crate")
}

fn place(node: &impl Spanned) -> Range<usize> {
    node.span().byte_range()
}

pub(crate) fn inserted(code: &str, place: usize, addition: &str) -> String {
    let (before, after) = code.split_at(place);

    [before, addition, after].concat()
}
