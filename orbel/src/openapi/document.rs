use std::collections::BTreeMap;

use http::{HeaderValue, Method};
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use super::operation::{Operation, describe_header};
use crate::conditional::{TAG_ROLE, is_change};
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
    let mut openapi = whole(config, &paths, &definitions);

    for route in routes {
        describe_tag(&mut openapi, route);
    }

    Ok(Document { openapi, inputs, kinds })
}

/// The `OpenAPI` document of these paths.
fn whole(config: &Config, paths: &BTreeMap<String, Map<String, Value>>, schemas: &Map<String, Value>) -> Value {
    json!({
        "openapi": "3.1.1",
        "info": { "title": config.name, "version": config.version },
        "paths": paths,
        "components": {
            "schemas": schemas,
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } }
        }
    })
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

/// Describes the `ETag` of a success that shows a resource: of a `POST`, what it creates.
fn describe_tag(openapi: &mut Value, route: &Route) {
    if route.method() != Method::GET && !shows_resource(openapi, route) {
        return;
    }

    let method = route.method().as_str().to_ascii_lowercase();
    let operation = openapi.get_mut("paths").and_then(|paths| paths.get_mut(route.path().to_string())?.get_mut(method));
    let responses = operation.and_then(|operation| operation.get_mut("responses")?.as_object_mut());
    let tagged: &[&str] = if route.method() == Method::POST { &["201"] } else { &["200", "201"] };
    let answers = responses.into_iter().flatten().filter(|(status, _)| tagged.contains(&status.as_str()));

    answers.for_each(|(_, response)| describe_header(response, "ETag", TAG_ROLE));
}

/// Tells whether the success of a write shows the same resource as the next `GET`: that of the path that a `PUT` or a
/// `PATCH` writes, or that of what the route creates.
pub(crate) fn shows_resource(openapi: &Value, route: &Route) -> bool {
    let of = |path: &str, method: &str, status: &str| resource(openapi.get("paths")?.get(path)?.get(method)?, status);
    let (path, method) = (route.path().to_string(), route.method().as_str().to_ascii_lowercase());
    let below = openapi.get("paths").and_then(Value::as_object).into_iter().flat_map(Map::keys);
    let created = below.filter(|read| is_under(read, &path)).map(|read| (of(read, "get", "200"), "201"));
    let changed = is_change(route.method()).then(|| (of(&path, "get", "200"), "200"));
    let mut reads = created.chain(changed).filter(|(read, _)| read.is_some());

    route.method() != Method::GET && reads.any(|(read, status)| of(&path, &method, status) == read)
}

/// The media type of the body that the route reads, if any.
pub(crate) fn body_type(openapi: &Value, route: &Route) -> Option<HeaderValue> {
    let method = route.method().as_str().to_ascii_lowercase();
    let operation = openapi.get("paths")?.get(route.path().to_string())?.get(method)?;
    let content = operation.pointer("/requestBody/content")?.as_object()?;

    content.keys().next().and_then(|media| HeaderValue::from_str(media).ok())
}

/// The name of the resource that an answer of an operation shows.
fn resource<'document>(operation: &'document Value, status: &str) -> Option<&'document Value> {
    let answer = operation.get("responses")?.get(status)?;

    answer.pointer("/content/application~1json/schema/properties/data/$ref")
}

/// Tells whether the path is the other one, then a parameter.
fn is_under(path: &str, folder: &str) -> bool {
    let id = path.strip_prefix(folder.trim_end_matches('/')).and_then(|rest| rest.strip_prefix("/{"));

    id.is_some_and(|id| !id.contains('/'))
}

/// The first word of the path after its version.
fn domain(route: &Route) -> Option<&str> {
    route.path().segments().find_map(|segment| match segment {
        Segment::Fixed(word) if !is_version(word) => Some(word),
        _ => None,
    })
}
