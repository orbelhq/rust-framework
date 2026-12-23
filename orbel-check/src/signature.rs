use syn::{FnArg, PatType, ReturnType, Signature, Type, TypePath};

use crate::syntax::last_name;

/// What Axum gives a handler or a middleware from the request: the extractors of Axum that Orbel describes and its own,
/// then the rest of the middlewares. One that a project writes counts as any parameter.
const EXTRACTORS: [&str; 13] = [
    "State",
    "Path",
    "Query",
    "Paging",
    "Precondition",
    "Session",
    "ClientIp",
    "Extension",
    "HeaderMap",
    "Json",
    "Form",
    "Request",
    "Next",
];
/// The type of a list of routes.
const LIST: &str = "Routes";

/// How many parameters a caller gives the function, `self` excluded: each element of a tuple is one, and Axum, not a
/// caller, gives the extractors of a handler.
pub(crate) fn parameters(signature: &Signature) -> usize {
    let is_handler = signature.asyncness.is_some() && signature.receiver().is_none();

    signature.inputs.iter().filter_map(typed).map(|parameter| given(&parameter.ty, is_handler)).sum()
}

const fn typed(input: &FnArg) -> Option<&PatType> {
    match input {
        FnArg::Typed(parameter) => Some(parameter),
        FnArg::Receiver(_) => None,
    }
}

fn given(kind: &Type, is_handler: bool) -> usize {
    match kind {
        Type::Tuple(tuple) => tuple.elems.iter().map(|element| given(element, is_handler)).sum(),
        Type::Reference(reference) => given(&reference.elem, false),
        Type::Path(path) => usize::from(!is_handler || !is_extractor(path)),
        _ => 1,
    }
}

fn is_extractor(kind: &TypePath) -> bool {
    EXTRACTORS.contains(&last_name(&kind.path).as_str())
}

/// Tells whether the function answers a list of routes, at once.
pub(crate) fn lists_routes(signature: &Signature) -> bool {
    match &signature.output {
        ReturnType::Type(_, kind) if signature.asyncness.is_none() => {
            matches!(&**kind, Type::Path(path) if last_name(&path.path) == LIST)
        }
        _ => false,
    }
}
