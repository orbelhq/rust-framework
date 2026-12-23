use std::collections::BTreeMap;

use http::StatusCode;
use jsonschema::error::{TypeKind, ValidationErrorKind};
use jsonschema::paths::LocationSegment;
use jsonschema::{JsonType, ValidationError};
use serde_json::{Value, json};
use serde_path_to_error::Segment;

use super::entries;
use crate::problem::Problem;

/// The most errors that an answer reports, so that a body of wrong fields cannot make a far larger answer.
pub(super) const MAX_ERRORS: usize = 100;

/// What the value of a field must be, for each keyword of JSON Schema. `{}` is the value of the keyword,
/// and `{kind}` the phrase of [`KINDS`] for it.
const DEMANDS: [(&str, &str); 19] = [
    ("required", "is required"),
    ("additionalProperties", "is unknown"),
    ("type", "must be {kind}"),
    ("format", "must be {kind}"),
    ("enum", "must be one of: {}"),
    ("anyOf", "must be one of: {}"),
    ("oneOf", "must be one of: {}"),
    ("const", "must be {}"),
    ("minLength", "must be at least {} characters"),
    ("maxLength", "must be at most {} characters"),
    ("minItems", "must be at least {} items"),
    ("maxItems", "must be at most {} items"),
    ("uniqueItems", "must not repeat an item"),
    ("minimum", "must be at least {}"),
    ("maximum", "must be at most {}"),
    ("exclusiveMinimum", "must be greater than {}"),
    ("exclusiveMaximum", "must be less than {}"),
    ("multipleOf", "must be a multiple of {}"),
    ("pattern", "must match {}"),
];

/// How a message names the types and the formats of JSON Schema.
const KINDS: [(&str, &str); 11] = [
    ("array", "an array"),
    ("boolean", "a boolean"),
    ("integer", "an integer"),
    ("number", "a number"),
    ("object", "an object"),
    ("string", "a string"),
    ("email", "a valid email address"),
    ("uri", "a valid http or https URL"),
    ("uuid", "a UUID"),
    ("date", "a date such as 2026-12-31"),
    ("date-time", "a date and time such as 2026-12-31T20:00:00Z"),
];

/// The 422 of an input that breaks its schema: the messages of each wrong field, by its name on the wire.
pub(super) fn of_schema(schema: &Value, errors: &[ValidationError<'_>]) -> Problem {
    let mut messages: BTreeMap<String, Vec<String>> = BTreeMap::new();

    let sentences = errors.iter().flat_map(precise).flat_map(|error| sentences(schema, error));

    for (name, message) in sentences.take(MAX_ERRORS) {
        messages.entry(name).or_default().push(message);
    }

    Problem::invalid(json!(messages))
}

/// The 422 of a value that follows the schema, and that its Rust type refuses: a type of the application that checks
/// itself, or a number out of its range. serde stops at the first one.
pub(super) fn of_type(error: &serde_path_to_error::Error<serde_json::Error>) -> Problem {
    let (place, reason) = (error.path().iter().map(typed_step).collect::<String>(), error.inner());
    let name = field(&place);

    if name.is_empty() {
        return Problem::new(StatusCode::UNPROCESSABLE_ENTITY, format!("The request is invalid: {reason}."));
    }

    let message = format!("The {name} field is invalid: {reason}.");
    Problem::invalid(json!({ name: [message] }))
}

/// A step to a field, for serde: `.row`, or `.1` for what it writes as `[1]`.
fn typed_step(segment: &Segment) -> String {
    format!(".{}", segment.to_string().trim_matches(['[', ']']))
}

/// The 422 of a file sent for a field of another type, one that takes any JSON.
pub(super) fn of_file(name: &str) -> Problem {
    Problem::invalid(json!({ name: [format!("The {name} field must not be a file.")] }))
}

/// The 422 of a text that holds a NUL character, at this place.
pub(super) fn of_nul(place: &str) -> Problem {
    let name = field(place);
    let message = format!("The {name} field must not contain the NUL character.");

    Problem::invalid(json!({ name: [message] }))
}

/// The errors of the only shape that the field may have besides `null`, or the error itself.
fn precise<'error>(error: &'error ValidationError<'_>) -> Vec<&'error ValidationError<'error>> {
    let shapes = match error.kind() {
        ValidationErrorKind::AnyOf { context } | ValidationErrorKind::OneOfNotValid { context } => context.as_slice(),
        _ => &[],
    };
    let chosen: Vec<_> = shapes.iter().filter(|errors| !errors.iter().any(asks_for_null)).collect();

    if let [only] = chosen.as_slice() { only.iter().flat_map(precise).collect() } else { vec![error] }
}

fn asks_for_null(error: &ValidationError<'_>) -> bool {
    matches!(error.kind(), ValidationErrorKind::Type { kind: TypeKind::Single(JsonType::Null) })
}

/// The name of each wrong field, with what it must be.
fn sentences(schema: &Value, error: &ValidationError<'_>) -> Vec<(String, String)> {
    let demand = demand(schema, error);

    names(error).into_iter().map(|name| (name.clone(), format!("The {name} field {demand}."))).collect()
}

/// The fields of an error: the one it is at, or those missing or unknown in it.
fn names(error: &ValidationError<'_>) -> Vec<String> {
    let place: String = error.instance_path().iter().map(step).collect();
    let inside = match error.kind() {
        ValidationErrorKind::Required { property } => vec![text(property)],
        ValidationErrorKind::AdditionalProperties { unexpected } => unexpected.clone(),
        _ => return vec![field(&place)],
    };

    inside.into_iter().map(|name| field(&format!("{place}.{name}"))).collect()
}

/// A step to a field, such as `.1` or `.row`.
fn step(segment: LocationSegment<'_>) -> String {
    match segment {
        LocationSegment::Index(index) => format!(".{index}"),
        LocationSegment::Property(name) => format!(".{name}"),
    }
}

/// The name of the field at a place, such as `seats.1.row`.
fn field(place: &str) -> String {
    place.strip_prefix('.').unwrap_or(place).to_owned()
}

/// What the value must be, from the keyword of the schema that it breaks.
fn demand(schema: &Value, error: &ValidationError<'_>) -> String {
    let path = error.schema_path().as_str();
    let keyword = path.rsplit('/').next().unwrap_or_default();
    let limits = schema.pointer(path).map(limits).unwrap_or_default();
    let known = DEMANDS.iter().find(|(name, _)| *name == keyword).filter(|_| !limits.is_empty());

    known.map_or_else(|| String::from("is invalid"), |(_, demand)| filled(demand, &limits))
}

fn filled(demand: &str, limits: &[String]) -> String {
    let kinds: Vec<&str> = limits.iter().map(|limit| kind(limit)).collect();

    demand.replace("{kind}", &kinds.join(" or ")).replace("{}", &limits.join(", "))
}

fn kind(name: &str) -> &str {
    KINDS.iter().find(|(kind, _)| *kind == name).map_or(name, |(_, phrase)| phrase)
}

/// The value of a keyword, or each of its choices but `null`. A shape that no name sums up is left out.
fn limits(value: &Value) -> Vec<String> {
    let named = entries(value).iter().filter_map(name);

    named.filter(|entry| !entry.is_null() && *entry != "null").map(text).collect()
}

/// The choice itself, or the constant of its schema.
fn name(choice: &Value) -> Option<&Value> {
    if choice.is_object() { choice.get("const") } else { Some(choice) }
}

fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}
