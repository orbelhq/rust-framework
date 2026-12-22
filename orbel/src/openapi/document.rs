use std::collections::BTreeMap;
use std::sync::Arc;

use http::Method;
use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use super::operation::Operation;
use crate::config::Config;
use crate::input::Contracts;
use crate::router::{Route, RouteError};

/// The `OpenAPI` document of the routes, and the contracts of their inputs.
///
/// # Errors
///
/// The first route whose handler does not take the parameters of its path, or whose input has no valid schema.
pub(crate) fn document(config: &Config, routes: &[Route]) -> Result<(Arc<Value>, Arc<Contracts>), RouteError> {
    let mut inputs = Contracts::default();
    let settings = SchemaSettings::draft2020_12().for_serialize().with(|settings| {
        settings.definitions_path = "/components/schemas".into();
    });
    let mut schemas = settings.into_generator();
    let paths = paths(routes, &mut schemas, &mut inputs)?;
    let definitions: Map<String, Value> = inputs.definitions().chain(schemas.take_definitions(true)).collect();
    let document = json!({
        "openapi": "3.1.1",
        "info": { "title": config.name, "version": config.version },
        "paths": paths,
        "components": {
            "schemas": definitions,
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } }
        }
    });

    Ok((Arc::new(document), Arc::new(inputs)))
}

/// The operations of a path, by method.
type Operations = Map<String, Value>;

/// The operations of each path, by method.
fn paths<'route>(
    routes: &'route [Route],
    schemas: &mut SchemaGenerator,
    inputs: &mut Contracts,
) -> Result<BTreeMap<&'route str, Operations>, RouteError> {
    let mut paths: BTreeMap<_, Operations> = BTreeMap::new();

    for route in routes {
        let method = route.method().as_str().to_ascii_lowercase();
        let described = described(route, Operation::new(schemas, inputs))?;
        paths.entry(route.path()).or_default().insert(method, operation(route, described)?.into());
    }

    Ok(paths)
}

/// The operation with what the handler of the route takes and answers.
fn described<'document>(
    route: &Route,
    mut operation: Operation<'document>,
) -> Result<Operation<'document>, RouteError> {
    route.describe(&mut operation);
    let refusal = operation.refused().map(|reason| RouteError::Input(format!("{route:?}"), reason.to_owned()));

    refusal.map_or(Ok(operation), Err)
}

fn operation(route: &Route, operation: Operation<'_>) -> Result<Map<String, Value>, RouteError> {
    let names: Vec<&str> = route.path().split('/').filter_map(parameter_name).collect();
    let mut members = operation.finish(&names).ok_or_else(|| RouteError::Parameters(format!("{route:?}")))?;
    members.insert(String::from("operationId"), id(route.method(), route.path()).into());
    members
        .insert(String::from("tags"), route.path().split('/').find(|word| names_a_domain(word)).into_iter().collect());
    members.extend(route.summary().map(|summary| (String::from("summary"), summary.into())));
    Ok(members)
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
