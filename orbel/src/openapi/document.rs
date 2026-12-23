use std::collections::BTreeMap;

use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use super::operation::Operation;
use crate::config::Config;
use crate::input::Contracts;
use crate::router::{Kind, Kinds, Route, RouteError, Segment};
use crate::version::is_version;

/// What the types of the handlers say of the routes.
#[derive(Debug)]
pub(crate) struct Document {
    /// The `OpenAPI` document.
    pub(crate) openapi: Value,
    /// The contracts of the inputs.
    pub(crate) inputs: Contracts,
    /// What the parameters of the paths take.
    pub(crate) kinds: Kinds,
}

/// Describes the routes from the types of their handlers.
///
/// # Errors
///
/// The first route whose handler does not take the parameters of its path, or reads them as other types than another
/// method of the path, or whose input has no valid schema.
pub(crate) fn document(config: &Config, routes: &[Route]) -> Result<Document, RouteError> {
    let mut inputs = Contracts::default();
    let settings = SchemaSettings::draft2020_12().for_serialize().with(|settings| {
        settings.definitions_path = "/components/schemas".into();
    });
    let mut schemas = settings.into_generator();
    let mut kinds = Kinds::new();
    let paths = paths(routes, &mut kinds, |route| operation(route, Operation::new(&mut schemas, &mut inputs)))?;
    let definitions: Map<String, Value> = inputs.definitions().chain(schemas.take_definitions(true)).collect();
    let openapi = json!({
        "openapi": "3.1.1",
        "info": { "title": config.name, "version": config.version },
        "paths": paths,
        "components": {
            "schemas": definitions,
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } }
        }
    });

    Ok(Document { openapi, inputs, kinds })
}

/// The operation of a route, and the kinds of the parameters of its path.
type Described = (Map<String, Value>, Vec<Kind>);

/// The operations of each path, by method.
fn paths(
    routes: &[Route],
    kinds: &mut Kinds,
    mut describe: impl FnMut(&Route) -> Result<Described, RouteError>,
) -> Result<BTreeMap<String, Map<String, Value>>, RouteError> {
    let mut paths: BTreeMap<_, Map<String, Value>> = BTreeMap::new();

    for route in routes {
        let (operation, read) = describe(route)?;

        if *kinds.entry(route.path().to_string()).or_insert_with(|| read.clone()) != read {
            return Err(RouteError::Conflict(route.to_string()));
        }

        let method = route.method().as_str().to_ascii_lowercase();
        paths.entry(route.path().to_string()).or_default().insert(method, operation.into());
    }

    Ok(paths)
}

/// The operation of the route, with what its handler takes and answers.
fn operation(route: &Route, mut operation: Operation<'_>) -> Result<Described, RouteError> {
    route.describe(&mut operation);

    if let Some(reason) = operation.refused() {
        return Err(RouteError::Input(route.to_string(), reason.to_owned()));
    }

    let described = operation.finish(&route.path().names());
    let (mut members, kinds) = described.ok_or_else(|| RouteError::Parameters(route.to_string()))?;
    members.insert(String::from("operationId"), route.name().into());
    members.insert(String::from("tags"), domain(route).into_iter().collect());
    members.extend(route.summary_text().map(|summary| (String::from("summary"), summary.into())));
    Ok((members, kinds))
}

/// The first word of the path after its version.
fn domain(route: &Route) -> Option<&str> {
    route.path().segments().find_map(|segment| match segment {
        Segment::Fixed(word) if !is_version(word) => Some(word),
        _ => None,
    })
}
