use proc_macro2::{Delimiter, Group, Ident, TokenStream, TokenTree};
use syn::Block;

use crate::expansion::{group, is_mark};

/// What a macro may take: an expression, read where it is called, or a name.
const FRAGMENTS: [&str; 2] = ["expr", "ident"];

/// A rule of a `macro_rules!`: the names that it takes, and what it writes, where `$name` is read as a name.
pub(crate) struct Rule {
    pub(crate) names: Vec<Ident>,
    pub(crate) body: Block,
}

/// The rules of a `macro_rules!`, unless one of them could write what no reading of it shows: it takes something else
/// than expressions and names, puts one in an attribute or calls it as a macro, or writes a repetition or a part of an
/// item.
pub(crate) fn rules(tokens: TokenStream) -> Option<Vec<Rule>> {
    let groups: Vec<Group> = tokens.into_iter().filter_map(group).collect();

    groups.chunks(2).map(|pair| rule(pair.first()?, pair.last()?)).collect()
}

fn rule(taken: &Group, written: &Group) -> Option<Rule> {
    let (names, kinds): (Vec<Ident>, Vec<Ident>) = fragments(taken.stream()).into_iter().unzip();
    let is_read = kinds.iter().all(|kind| FRAGMENTS.contains(&kind.to_string().as_str()));
    let body = named(written, Delimiter::Brace).filter(|_| is_read)?;

    Some(Rule { names, body: syn::parse2(TokenTree::from(body).into()).ok()? })
}

/// The name and the kind of each `$name:kind`, at any depth.
fn fragments(tokens: TokenStream) -> Vec<(Ident, Ident)> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let own = tokens.windows(4).filter_map(|taken| match taken {
        [mark, TokenTree::Ident(name), _, TokenTree::Ident(kind)] if is_mark(mark, '$') => {
            Some((name.clone(), kind.clone()))
        }
        _ => None,
    });
    let groups = tokens.iter().cloned().filter_map(group);

    own.chain(groups.flat_map(|group| fragments(group.stream()))).collect()
}

/// The group with each `$name` as a name, unless one of them is in an attribute or the name of a macro, or a `$` is
/// that of a repetition.
fn named(written: &Group, delimiter: Delimiter) -> Option<Group> {
    let tokens: Vec<TokenTree> = written.stream().into_iter().collect();
    let names = tokens.windows(2).map(|pair| matches!(pair, [_, TokenTree::Ident(_)])).chain([false]);
    let kept = tokens.iter().zip(names).filter(|(token, is_before_name)| !(*is_before_name && is_mark(token, '$')));
    let content: Option<TokenStream> = kept.map(|(token, _)| read(token)).collect();
    let mut group = Group::new(delimiter, content.filter(|_| !is_hiding(&tokens))?);
    group.set_span(written.span());

    Some(group)
}

fn read(token: &TokenTree) -> Option<TokenTree> {
    match token {
        TokenTree::Group(group) => named(group, group.delimiter()).map(TokenTree::from),
        other => (!is_mark(other, '$')).then(|| other.clone()),
    }
}

/// Tells whether a `$name` hides here what no reading of the macro shows.
fn is_hiding(tokens: &[TokenTree]) -> bool {
    tokens.windows(2).any(writes_attribute) || tokens.windows(4).any(calls_macro)
}

/// `#[$name]`.
fn writes_attribute(pair: &[TokenTree]) -> bool {
    match pair {
        [mark, TokenTree::Group(group)] => is_mark(mark, '#') && group.stream().to_string().contains('$'),
        _ => false,
    }
}

/// `$name!(...)`.
fn calls_macro(call: &[TokenTree]) -> bool {
    match call {
        [mark, TokenTree::Ident(_), bang, TokenTree::Group(_)] => is_mark(mark, '$') && is_mark(bang, '!'),
        _ => false,
    }
}
