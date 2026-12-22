use serde_json::Value;

/// The methods that a route needs. The framework answers `HEAD` and `OPTIONS` by itself.
const METHODS: [&str; 6] = ["get", "put", "post", "delete", "patch", "trace"];

/// The operations of an `OpenAPI` document, such as `GET /v1/products/{id}`.
pub(crate) fn operations(document: &Value) -> Vec<String> {
    let paths = document.get("paths").and_then(Value::as_object).into_iter().flatten();

    paths.flat_map(|(path, methods)| of_path(path, methods)).collect()
}

fn of_path(path: &str, methods: &Value) -> impl Iterator<Item = String> {
    let known = METHODS.into_iter().filter(|method| methods.get(*method).is_some());

    known.map(move |method| format!("{} {path}", method.to_uppercase()))
}

/// The operations of the domain that `make api` writes for a collection.
pub(crate) fn served(collection: &str) -> [String; 5] {
    [("GET", ""), ("POST", ""), ("GET", "/{id}"), ("PATCH", "/{id}"), ("DELETE", "/{id}")]
        .map(|(method, member)| format!("{method} {collection}{member}"))
}

/// The operations of `some` that `others` do not have, whatever the names of the parameters of their paths.
pub(crate) fn missing(some: &[String], others: &[String]) -> Vec<String> {
    let others: Vec<String> = others.iter().map(|operation| unnamed(operation)).collect();

    some.iter().filter(|operation| !others.contains(&unnamed(operation))).cloned().collect()
}

/// `GET /v1/products/{}` for `GET /v1/products/{id}`.
fn unnamed(operation: &str) -> String {
    let texts = operation.split('{').map(after_name);

    texts.collect::<Vec<_>>().join("{}")
}

fn after_name(text: &str) -> &str {
    text.split_once('}').map_or(text, |(_name, after)| after)
}
