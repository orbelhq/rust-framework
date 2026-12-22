use std::ops::Range;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, ExprLit, ExprMethodCall, File, Lit};

use crate::output::Failure;

/// A call such as `.version(1, served(V1, &context))`, by its places in the code.
#[derive(Debug, Clone)]
pub(crate) struct Call {
    /// From its dot to its closing parenthesis.
    pub(crate) whole: Range<usize>,
    /// What follows the number of the version.
    pub(crate) rest: Range<usize>,
}

/// Looks for the call of a method whose first argument is the number of a version.
struct Search<'a> {
    method: &'a str,
    version: u32,
    found: Option<Call>,
}

/// The call of the method for this version, `None` when the code has none.
pub(crate) fn call(code: &str, method: &str, version: u32) -> Result<Option<Call>, Failure> {
    let file: File = syn::parse_str(code)?;
    let mut search = Search { method, version, found: None };
    search.visit_file(&file);

    Ok(search.found)
}

impl Call {
    fn of(call: &ExprMethodCall) -> Self {
        let end = call.span().byte_range().end;
        let rest = call.args.iter().nth(1).map_or(end..end, |rest| rest.span().byte_range());

        Self { whole: call.dot_token.span().byte_range().start..end, rest }
    }
}

impl Search<'_> {
    fn is_met(&self, call: &ExprMethodCall) -> bool {
        call.method == self.method && call.args.first().and_then(number) == Some(self.version)
    }
}

impl<'ast> Visit<'ast> for Search<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if self.is_met(call) {
            self.found = Some(Call::of(call));
        }

        visit::visit_expr_method_call(self, call);
    }
}

fn number(argument: &Expr) -> Option<u32> {
    let Expr::Lit(ExprLit { lit: Lit::Int(number), .. }) = argument else { return None };

    number.base10_parse().ok()
}
