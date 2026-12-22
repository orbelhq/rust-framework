use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Result, Token};

use crate::syntax::last_name;

/// What a condition may name: the check builds the tests with every feature, and a platform needs code of its own.
const ALLOWED: [&str; 5] = ["test", "feature", "unix", "windows", "target_os"];
/// What joins conditions: without any, it is always true or always false.
const JOINS: [&str; 3] = ["all", "any", "not"];

/// The conditions between two parentheses.
type Conditions = Punctuated<Meta, Token![,]>;

/// Tells whether an attribute is a `cfg` or a `cfg_attr` that can hide code from the check.
pub(crate) fn hides(attribute: &Attribute) -> bool {
    let conditions = attribute.parse_args_with(Conditions::parse_terminated);

    match last_name(attribute.path()).as_str() {
        "cfg" => !all_known(conditions),
        "cfg_attr" => !first_known(conditions),
        _ => false,
    }
}

/// Tells whether there are conditions, and only known ones: `false` is not even one.
fn all_known(conditions: Result<Conditions>) -> bool {
    conditions.is_ok_and(|conditions| !conditions.is_empty() && conditions.iter().all(is_known))
}

/// Tells whether the first part of a `cfg_attr`, its condition, is known, and whether no attribute after it holds
/// another one.
fn first_known(parts: Result<Conditions>) -> bool {
    let mut parts = parts.into_iter().flatten();

    parts.next().is_some_and(|condition| is_known(&condition)) && !parts.any(|attribute| is_conditional(&attribute))
}

fn is_conditional(attribute: &Meta) -> bool {
    ["cfg", "cfg_attr"].contains(&last_name(attribute.path()).as_str())
}

fn is_known(condition: &Meta) -> bool {
    let name = last_name(condition.path());

    match condition {
        Meta::List(list) if JOINS.contains(&name.as_str()) => {
            all_known(list.parse_args_with(Conditions::parse_terminated))
        }
        _ => ALLOWED.contains(&name.as_str()),
    }
}
