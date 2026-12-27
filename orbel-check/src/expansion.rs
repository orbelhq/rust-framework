use proc_macro2::{Group, TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, Token};

/// The expressions between two commas.
type Expressions = Punctuated<Expr, Token![,]>;

/// The expressions that a macro call holds, so that no code hides in it: the arguments, and the blocks of what is
/// not Rust, such as an arm of `select!`.
pub(crate) fn expressions(tokens: TokenStream) -> Vec<Expr> {
    Expressions::parse_terminated
        .parse2(tokens.clone())
        .map_or_else(|_| pieces(tokens).into_iter().flat_map(expressions_of).collect(), Vec::from_iter)
}

/// The tokens between two commas.
fn pieces(tokens: TokenStream) -> Vec<TokenStream> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();

    tokens.split(|token| is_mark(token, ',')).map(|piece| piece.iter().cloned().collect()).collect()
}

fn expressions_of(piece: TokenStream) -> Vec<Expr> {
    syn::parse2(piece.clone())
        .map_or_else(|_| piece.into_iter().filter_map(group).flat_map(inside).collect(), |expression| vec![expression])
}

pub(crate) fn group(token: TokenTree) -> Option<Group> {
    match token {
        TokenTree::Group(group) => Some(group),
        _ => None,
    }
}

/// The block that a group is, or the expressions that it holds.
fn inside(group: Group) -> Vec<Expr> {
    let content = group.stream();

    syn::parse2(TokenTree::from(group).into()).map_or_else(|_| expressions(content), |block| vec![block])
}

/// The attributes that a macro call holds, at any depth.
pub(crate) fn attributes(tokens: TokenStream) -> Vec<Attribute> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let own = tokens.windows(2).filter_map(|pair| attribute(pair.iter().cloned().collect()));
    let groups = tokens.iter().cloned().filter_map(group);

    own.chain(groups.flat_map(|group| attributes(group.stream()))).collect()
}

/// The attribute that a `#` and the group after it are.
fn attribute(pair: TokenStream) -> Option<Attribute> {
    Attribute::parse_outer.parse2(pair).ok()?.pop()
}

/// Tells whether the token is this mark.
pub(crate) fn is_mark(token: &TokenTree, mark: char) -> bool {
    matches!(token, TokenTree::Punct(found) if found.as_char() == mark)
}
