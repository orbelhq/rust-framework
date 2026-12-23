use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Result, Token};

use crate::syntax::last_name;

/// What a condition may name: the check builds the tests with every feature, and a platform needs code of its own.
const ALLOWED: [&str; 5] = ["test", "feature", "unix", "windows", "target_os"];
/// What a condition may exclude: the check never builds the code that a test or a feature takes away.
const PLATFORMS: [&str; 3] = ["unix", "windows", "target_os"];

/// The conditions between two parentheses.
type Conditions = Punctuated<Meta, Token![,]>;

/// Tells whether an attribute is a `cfg` or a `cfg_attr` that can hide code from the check.
pub(crate) fn hides(attribute: &Attribute) -> bool {
    let conditions = attribute.parse_args_with(Conditions::parse_terminated);

    match last_name(attribute.path()).as_str() {
        "cfg" => !all_known(conditions, &ALLOWED),
        "cfg_attr" => !first_known(conditions),
        _ => false,
    }
}

/// Tells whether an attribute takes its item away with a feature: `cfg(not(feature = "sqlite"))`. On a trait or an
/// implementation that holds nothing, it hides no code: it is the twin of the one that the feature brings.
pub(crate) fn is_without_feature(attribute: &Attribute) -> bool {
    let condition = attribute.parse_args::<Meta>().ok().filter(|_| last_name(attribute.path()) == "cfg");
    let excluded = condition.as_ref().and_then(|condition| condition.require_list().ok());
    let excluded = excluded.filter(|list| last_name(&list.path) == "not").map(syn::MetaList::parse_args::<Meta>);

    excluded.and_then(Result::ok).is_some_and(|condition| is_known(&condition, &["feature"]))
}

/// Tells whether there are conditions, and only these ones: without any, it is always true or always false, and
/// `false` is not even one.
fn all_known(conditions: Result<Conditions>, names: &[&str]) -> bool {
    let conditions = conditions.unwrap_or_default();

    !conditions.is_empty() && conditions.iter().all(|condition| is_known(condition, names))
}

/// Tells whether the first part of a `cfg_attr`, its condition, is known, and whether no attribute after it holds
/// another one.
fn first_known(parts: Result<Conditions>) -> bool {
    let mut parts = parts.into_iter().flatten();

    parts.next().is_some_and(|condition| is_known(&condition, &ALLOWED))
        && !parts.any(|attribute| is_conditional(&attribute))
}

fn is_conditional(attribute: &Meta) -> bool {
    ["cfg", "cfg_attr"].contains(&last_name(attribute.path()).as_str())
}

fn is_known(condition: &Meta, names: &[&str]) -> bool {
    let name = last_name(condition.path());

    match condition {
        Meta::List(list) => all_known(list.parse_args_with(Conditions::parse_terminated), inside(&name, names)),
        _ => names.contains(&name.as_str()),
    }
}

/// What the conditions that `join` holds may name.
fn inside<'names>(join: &str, names: &'names [&'names str]) -> &'names [&'names str] {
    match join {
        "all" | "any" => names,
        "not" => &PLATFORMS,
        _ => &[],
    }
}
