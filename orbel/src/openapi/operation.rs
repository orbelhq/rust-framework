use std::borrow::Cow;
use std::collections::BTreeMap;

use http::StatusCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::{Map, Value, json};

use crate::input::Contracts;
use crate::problem::title;
use crate::router::Kind;

/// The description of one route in the `OpenAPI` document, which the extractors and the answer of its handler fill in.
#[derive(Debug)]
pub struct Operation<'document> {
    schemas: &'document mut SchemaGenerator,
    inputs: &'document mut Contracts,
    /// Why the schema of an input is not valid.
    refused: Option<String>,
    path: PathParameters,
    parameters: Vec<Value>,
    /// By status, in their order, before the `default` one.
    responses: BTreeMap<String, Value>,
    members: Map<String, Value>,
}

/// The schemas of the parameters of the path, as the type inside [`Path`](crate::Path) gives them.
#[derive(Debug)]
enum PathParameters {
    /// Of a tuple or of a single value, in the order of the path.
    Ordered(Vec<Value>),
    /// Of a struct, by the names of its fields.
    Named(Map<String, Value>),
}

impl<'document> Operation<'document> {
    pub(super) fn new(schemas: &'document mut SchemaGenerator, inputs: &'document mut Contracts) -> Self {
        Self {
            schemas,
            inputs,
            refused: None,
            path: PathParameters::Ordered(Vec::new()),
            parameters: Vec::new(),
            responses: BTreeMap::new(),
            members: Map::new(),
        }
    }

    /// The JSON Schema of a type: a reference to the components of the document when the type has a name.
    pub fn schema<T: JsonSchema>(&mut self) -> Value {
        self.schemas.subschema_for::<T>().to_value()
    }

    /// Adds a parameter, written as a Parameter Object of `OpenAPI`.
    pub fn parameter(&mut self, parameter: Value) {
        self.parameters.push(parameter);
    }

    /// Adds an answer, whose JSON has this schema.
    pub fn answer(&mut self, status: StatusCode, schema: &Value) {
        let content = json!({ "application/json": { "schema": schema } });
        let response = json!({ "description": title(status), "content": content });

        self.responses.insert(status.as_str().to_owned(), response);
    }

    /// Describes a header of an answer that was added before, such as `ETag`: a text.
    pub fn header(&mut self, status: StatusCode, name: &str, description: &str) {
        if let Some(response) = self.responses.get_mut(status.as_str()) {
            describe_header(response, name, description);
        }
    }

    /// Adds an answer without a body.
    pub fn empty_answer(&mut self, status: StatusCode) {
        self.responses.insert(status.as_str().to_owned(), json!({ "description": title(status) }));
    }

    /// Adds an error that the route may answer, as problem details.
    pub fn refusal(&mut self, status: StatusCode) {
        let response = self.problem(title(status));

        self.responses.insert(status.as_str().to_owned(), response);
    }

    /// Asks for the bearer token of a session.
    pub(crate) fn secured(&mut self) {
        self.members.insert(String::from("security"), json!([{ "Session": [] }]));
        self.refusal(StatusCode::UNAUTHORIZED);
    }

    /// Asks for the `If-Match` that a [`Precondition`](crate::Precondition) describes.
    pub(crate) fn requires_version(&mut self) {
        let sent = self.parameters.iter_mut().filter(|parameter| parameter.get("name") == Some(&json!("If-Match")));

        sent.filter_map(Value::as_object_mut)
            .for_each(|members| drop(members.insert(String::from("required"), true.into())));
        self.refusal(StatusCode::PRECONDITION_REQUIRED);
    }

    /// Asks for an `Idempotency-Key`.
    pub(crate) fn idempotent(&mut self) {
        let description =
            "A new UUID for each operation, and the same one to try it again: the answer is then the first one.";

        self.parameter(json!({
            "name": "Idempotency-Key", "in": "header", "required": true, "description": description,
            "schema": { "type": "string" }
        }));

        for status in [StatusCode::OK, StatusCode::CREATED, StatusCode::ACCEPTED, StatusCode::NO_CONTENT] {
            self.header(status, "Idempotent-Replayed", "true when the answer is the one that the key already got.");
        }

        for status in [StatusCode::BAD_REQUEST, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY] {
            self.refusal(status);
        }
    }

    /// Sets the parameters of the path: the fields of a struct, the values of a tuple, or a single value.
    pub(crate) fn path_parameters<T: JsonSchema>(&mut self) {
        let several = PathParameters::several(&T::json_schema(self.schemas).to_value());

        self.path = several.unwrap_or_else(|| PathParameters::Ordered(vec![self.schema::<T>()]));
    }

    /// Sets the schema of the JSON body, which may be missing when it has no required field.
    pub(crate) fn body<T: JsonSchema + 'static>(&mut self) {
        let schema = self.input::<T>();
        let required = schema.pointer("/required/0").is_some();

        self.request_body("application/json", &schema, required);
    }

    /// Sets the schema of the form that the body is.
    pub(crate) fn form<T: JsonSchema + 'static>(&mut self) {
        let schema = self.input::<T>();

        self.request_body("multipart/form-data", &schema, true);
    }

    fn request_body(&mut self, media: &str, schema: &Value, required: bool) {
        let body = json!({ "required": required, "content": { media: { "schema": schema } } });

        self.members.insert(String::from("requestBody"), body);
    }

    /// Adds a parameter of the query string for each field of `T`.
    pub(crate) fn query<T: JsonSchema + 'static>(&mut self) {
        let schema = self.input::<T>();

        self.parameters.extend(in_query(&schema));
    }

    /// The schema of an input, which its contract checks.
    fn input<T: JsonSchema + 'static>(&mut self) -> Value {
        let declared = self.inputs.declare::<T>().map(|contract| contract.described());

        declared.unwrap_or_else(|error| {
            self.refused = Some(error.to_string());
            Value::Null
        })
    }

    /// Why the document cannot describe an input, if it cannot.
    pub(super) fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The Operation Object of a route whose path has these parameters, and the kind of each; `None` when the handler
    /// does not take them.
    pub(super) fn finish(mut self, names: &[&str]) -> Option<(Map<String, Value>, Vec<Kind>)> {
        let (mut parameters, kinds): (Vec<_>, _) = self.path.of(names, self.schemas.definitions())?.into_iter().unzip();
        parameters.append(&mut self.parameters);
        let failure = self.problem("Any other error");
        self.responses.insert(String::from("default"), failure);
        self.members.insert(String::from("parameters"), parameters.into());
        self.members.insert(String::from("responses"), Map::from_iter(self.responses).into());

        Some((self.members, kinds))
    }

    fn problem(&mut self, description: &str) -> Value {
        let schema = self.schema::<ProblemDetails>();

        json!({ "description": description, "content": { "application/problem+json": { "schema": schema } } })
    }
}

impl PathParameters {
    /// The parameters that a tuple or a struct of this schema holds, `None` for a single value.
    fn several(schema: &Value) -> Option<Self> {
        let values = schema.get("prefixItems").and_then(Value::as_array).cloned().map(Self::Ordered);
        let fields = || schema.get("properties").and_then(Value::as_object).cloned().map(Self::Named);

        values.or_else(fields)
    }

    fn len(&self) -> usize {
        match self {
            Self::Ordered(schemas) => schemas.len(),
            Self::Named(fields) => fields.len(),
        }
    }

    /// The parameters of these names with their kinds, `None` when the handler takes others.
    fn of(&self, names: &[&str], definitions: &Map<String, Value>) -> Option<Vec<(Value, Kind)>> {
        let described = |(place, name): (usize, &&str)| {
            let schema = self.schema(place, name)?;
            let kind = Kind::of(resolved(schema, definitions));

            Some((in_path(name, &kind.schema(schema)), kind))
        };

        if names.len() == self.len() { names.iter().enumerate().map(described).collect() } else { None }
    }

    /// The schema of the parameter at a place of the path.
    fn schema(&self, place: usize, name: &str) -> Option<&Value> {
        match self {
            Self::Ordered(schemas) => schemas.get(place),
            Self::Named(fields) => fields.get(name),
        }
    }
}

/// The schema that a reference leads to, or the schema itself.
fn resolved<'schema>(schema: &'schema Value, definitions: &'schema Map<String, Value>) -> &'schema Value {
    let name = schema.get("$ref").and_then(Value::as_str).and_then(|reference| reference.rsplit('/').next());

    name.and_then(|name| definitions.get(name)).unwrap_or(schema)
}

/// Adds a header to a Response Object.
pub(super) fn describe_header(response: &mut Value, name: &str, description: &str) {
    let headers = response.as_object_mut().map(|members| members.entry("headers").or_insert_with(|| json!({})));

    if let Some(headers) = headers.and_then(Value::as_object_mut) {
        headers.insert(name.to_owned(), json!({ "description": description, "schema": { "type": "string" } }));
    }
}

/// The parameters of a query string of this schema, one for each field.
fn in_query(schema: &Value) -> Vec<Value> {
    let required = schema.get("required").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let fields = schema.get("properties").and_then(Value::as_object).into_iter().flatten();
    let parameter = |(name, field): (&String, &Value)| {
        let required = required.contains(&Value::from(name.as_str()));

        json!({ "name": name, "in": "query", "required": required, "schema": field })
    };

    fields.map(parameter).collect()
}

fn in_path(name: &str, schema: &Value) -> Value {
    json!({ "name": name, "in": "path", "required": true, "schema": schema })
}

/// The JSON of a [`Problem`](crate::Problem).
struct ProblemDetails;

impl JsonSchema for ProblemDetails {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Problem")
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "description": "An error, as RFC 9457 problem details.",
            "required": ["type", "title", "status"],
            "properties": {
                "type": { "type": "string" },
                "title": { "type": "string" },
                "status": { "type": "integer" },
                "detail": { "type": "string" },
                "instance": { "type": "string", "format": "uri-reference" },
                "errors": {
                    "type": "object",
                    "description": "The messages of each wrong field of a 422.",
                    "additionalProperties": { "type": "array", "items": { "type": "string" } }
                }
            }
        })
    }
}
