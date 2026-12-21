use std::collections::BTreeMap;

use http::Method;
use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use super::operation::Operation;
use crate::router::Route;

/// The title and the version of the API, as its document shows them.
#[derive(Debug, Clone)]
pub(crate) struct Info {
    pub(crate) title: String,
    pub(crate) version: String,
}

/// The `OpenAPI` document of the routes.
pub(crate) fn document(info: &Info, routes: &[Route]) -> Value {
    let settings = SchemaSettings::draft2020_12().for_serialize().with(|settings| {
        settings.definitions_path = "/components/schemas".into();
    });
    let mut schemas = settings.into_generator();
    let paths = paths(routes, &mut schemas);

    json!({
        "openapi": "3.1.1",
        "info": { "title": info.title, "version": info.version },
        "paths": paths,
        "components": {
            "schemas": schemas.take_definitions(true),
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } }
        }
    })
}

/// The operations of each path, by method.
fn paths<'route>(routes: &'route [Route], schemas: &mut SchemaGenerator) -> BTreeMap<&'route str, Map<String, Value>> {
    let mut paths: BTreeMap<_, Map<_, _>> = BTreeMap::new();

    for route in routes {
        let method = route.method().as_str().to_ascii_lowercase();
        paths.entry(route.path()).or_default().insert(method, operation(route, schemas).into());
    }

    paths
}

fn operation(route: &Route, schemas: &mut SchemaGenerator) -> Map<String, Value> {
    let mut operation = Operation::new(schemas);
    route.describe(&mut operation);
    let names = route.path().split('/').filter_map(parameter_name);
    let mut members = operation.finish(names);
    members.insert(String::from("operationId"), id(route.method(), route.path()).into());
    members
        .insert(String::from("tags"), route.path().split('/').find(|word| names_a_domain(word)).into_iter().collect());
    members.extend(route.summary().map(|summary| (String::from("summary"), summary.into())));
    members
}

/// The name of the parameter `{name}`.
fn parameter_name(segment: &str) -> Option<&str> {
    segment.strip_prefix('{')?.strip_suffix('}')
}

/// Tells whether a segment is neither a version, such as `v1`, nor a parameter.
fn names_a_domain(segment: &str) -> bool {
    let version = segment.strip_prefix('v').is_some_and(|number| number.parse::<u32>().is_ok());

    !segment.is_empty() && !version && parameter_name(segment).is_none()
}

/// The id of an operation, that no other one has: `patch_v1_users_by_id` for `PATCH /v1/users/{id}`.
fn id(method: &Method, path: &str) -> String {
    let words = path.replace('{', "by_").replace(|letter: char| !letter.is_ascii_alphanumeric(), "_");

    format!("{}_{}", method.as_str().to_ascii_lowercase(), words.trim_matches('_'))
}
