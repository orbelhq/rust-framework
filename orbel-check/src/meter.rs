use syn::visit::{self, Visit};
use syn::{
    BinOp, Block, Expr, ExprAsync, ExprBinary, ExprBlock, ExprClosure, ExprConst, ExprForLoop, ExprIf, ExprLoop,
    ExprMatch, ExprTryBlock, ExprUnsafe, ExprWhile, Item, LocalInit, Macro, PatGuard, Signature, Stmt,
};

use crate::expansion::expressions;
use crate::signature::lists_routes;

/// Cyclomatic complexity of a function.
const MAX_COMPLEXITY: usize = 5;
/// Statements of a function, closures included.
const MAX_STATEMENTS: usize = 12;
/// Lines between the braces of a function.
const MAX_LINES: usize = 20;
/// Blocks inside blocks of a function: an `if` in an `if` is at depth 2.
const MAX_NESTING: usize = 2;

/// What is measured, its value and its limit.
type Measure = (&'static str, usize, usize);

/// The measures of a function body, its nested items excluded.
#[derive(Default)]
struct Meter {
    /// The bodies of the closures of a constant, left to be measured alone; a function includes its own.
    apart: Option<Vec<Expr>>,
    complexity: usize,
    statements: usize,
    depth: usize,
    nesting: usize,
}

/// The limits that the function breaks, one message each. The list of the routes of a domain may be long, as a table.
pub(crate) fn breaches(signature: &Signature, body: &Block) -> Vec<String> {
    let mut meter = Meter { complexity: 1, ..Meter::default() };
    meter.visit_block(body);

    let is_list = lists_routes(signature) && body.stmts.len() == 1 && meter.is_declarative();
    let lines = if is_list { 0 } else { body_lines(body) };

    over([meter.measures().as_slice(), &[("lines", lines, MAX_LINES)]].concat())
}

/// The limits that the value of a constant breaks, each of its closures measured alone as a function. A table may be
/// long.
pub(crate) fn value_breaches(value: &Expr) -> Vec<String> {
    let mut meter = Meter { complexity: 1, apart: Some(Vec::new()), ..Meter::default() };
    meter.visit_body(value);
    let closures = meter.apart.take().unwrap_or_default();

    over(meter.measures().to_vec()).into_iter().chain(closures.iter().flat_map(closure_breaches)).collect()
}

fn closure_breaches(body: &Expr) -> Vec<String> {
    let mut meter = Meter { complexity: 1, ..Meter::default() };
    meter.visit_body(body);

    over(meter.measures().to_vec())
}

fn over(measures: Vec<Measure>) -> Vec<String> {
    let over = measures.into_iter().filter(|(_, measure, limit)| measure > limit);

    over.map(|(name, measure, limit)| format!("{name} {measure} is over the limit of {limit}")).collect()
}

/// The lines between the braces of `body`.
fn body_lines(body: &Block) -> usize {
    let braces = body.brace_token.span;

    braces.close().start().line.saturating_sub(braces.open().start().line + 1)
}

impl Meter {
    const fn measures(&self) -> [Measure; 3] {
        [
            ("cyclomatic complexity", self.complexity, MAX_COMPLEXITY),
            ("statements", self.statements, MAX_STATEMENTS),
            ("nesting depth", self.nesting, MAX_NESTING),
        ]
    }

    /// Tells whether the code decides nothing, and holds no block and no closure.
    const fn is_declarative(&self) -> bool {
        self.complexity == 1 && self.nesting == 0
    }

    /// Visits a block one level deeper.
    fn nested(&mut self, visit: impl FnOnce(&mut Self)) {
        self.depth += 1;
        self.nesting = self.nesting.max(self.depth);
        visit(self);
        self.depth -= 1;
    }

    /// Visits the body of a closure or of a match arm: its braces do not open a second level.
    fn visit_body(&mut self, body: &Expr) {
        match body {
            Expr::Block(block) if block.label.is_none() => self.visit_block(&block.block),
            other => self.visit_expr(other),
        }
    }

    /// Visits the patterns, guards and bodies of the arms of a match.
    fn visit_arms(&mut self, node: &ExprMatch) {
        for arm in &node.arms {
            self.visit_pat(&arm.pat);
            self.visit_body(&arm.body);
        }
    }
}

impl<'ast> Visit<'ast> for Meter {
    fn visit_item(&mut self, _: &'ast Item) {}

    fn visit_macro(&mut self, node: &'ast Macro) {
        for expression in expressions(node.tokens.clone()) {
            self.visit_expr(&expression);
        }
    }

    fn visit_block(&mut self, node: &'ast Block) {
        self.statements += node.stmts.iter().filter(|statement| !matches!(statement, Stmt::Item(_))).count();
        visit::visit_block(self, node);
    }

    fn visit_expr_if(&mut self, node: &'ast ExprIf) {
        self.complexity += 1;
        self.visit_expr(&node.cond);
        self.nested(|meter| meter.visit_block(&node.then_branch));

        if let Some((_, otherwise)) = &node.else_branch {
            self.visit_expr(otherwise);
        }
    }

    fn visit_expr_match(&mut self, node: &'ast ExprMatch) {
        self.complexity += node.arms.len().saturating_sub(1);
        self.visit_expr(&node.expr);
        self.nested(|meter| meter.visit_arms(node));
    }

    fn visit_pat_guard(&mut self, node: &'ast PatGuard) {
        self.complexity += 1;
        visit::visit_pat_guard(self, node);
    }

    fn visit_expr_while(&mut self, node: &'ast ExprWhile) {
        self.complexity += 1;
        self.visit_expr(&node.cond);
        self.nested(|meter| meter.visit_block(&node.body));
    }

    fn visit_expr_for_loop(&mut self, node: &'ast ExprForLoop) {
        self.complexity += 1;
        self.visit_expr(&node.expr);
        self.nested(|meter| meter.visit_block(&node.body));
    }

    fn visit_expr_loop(&mut self, node: &'ast ExprLoop) {
        self.complexity += 1;
        self.nested(|meter| meter.visit_block(&node.body));
    }

    fn visit_local_init(&mut self, node: &'ast LocalInit) {
        self.complexity += usize::from(node.diverge.is_some());
        visit::visit_local_init(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast ExprBinary) {
        self.complexity += usize::from(matches!(node.op, BinOp::And(_) | BinOp::Or(_)));
        visit::visit_expr_binary(self, node);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if let Some(closures) = &mut self.apart {
            closures.push(node.body.as_ref().clone());
            return;
        }

        self.nested(|meter| meter.visit_body(&node.body));
    }

    fn visit_expr_block(&mut self, node: &'ast ExprBlock) {
        // `{}` in a macro call is a value, such as an empty object of `json!`.
        if node.block.stmts.is_empty() {
            return;
        }

        self.nested(|meter| meter.visit_block(&node.block));
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.nested(|meter| meter.visit_block(&node.block));
    }

    fn visit_expr_const(&mut self, node: &'ast ExprConst) {
        self.nested(|meter| meter.visit_block(&node.block));
    }

    fn visit_expr_try_block(&mut self, node: &'ast ExprTryBlock) {
        self.nested(|meter| meter.visit_block(&node.block));
    }

    fn visit_expr_unsafe(&mut self, node: &'ast ExprUnsafe) {
        self.nested(|meter| meter.visit_block(&node.block));
    }
}
