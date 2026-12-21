use std::borrow::Cow;

use http::StatusCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::{Map, Value, json};

/// The description of one route in the `OpenAPI` document, which the extractors and the answer of its handler fill in.
#[derive(Debug)]
pub struct Operation<'document> {
    schemas: &'document mut SchemaGenerator,
    path: PathParameters,
    parameters: Vec<Value>,
    responses: Map<String, Value>,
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
    pub(super) fn new(schemas: &'document mut SchemaGenerator) -> Self {
        Self {
            schemas,
            path: PathParameters::Ordered(Vec::new()),
            parameters: Vec::new(),
            responses: Map::new(),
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
        let response = json!({ "description": reason(status), "content": content });

        self.responses.insert(status.as_str().to_owned(), response);
    }

    /// Adds an answer without a body.
    pub fn empty_answer(&mut self, status: StatusCode) {
        self.responses.insert(status.as_str().to_owned(), json!({ "description": reason(status) }));
    }

    /// Adds an error that the route may answer, as problem details.
    pub fn refusal(&mut self, status: StatusCode) {
        let response = self.problem(reason(status));

        self.responses.insert(status.as_str().to_owned(), response);
    }

    /// Asks for the bearer token of a session.
    pub(crate) fn secured(&mut self) {
        self.members.insert(String::from("security"), json!([{ "bearer": [] }]));
        self.refusal(StatusCode::UNAUTHORIZED);
    }

    /// Sets the parameters of the path: the fields of a struct, the values of a tuple, or a single value.
    pub(crate) fn path_parameters<T: JsonSchema>(&mut self) {
        let several = PathParameters::several(&T::json_schema(self.schemas).to_value());

        self.path = several.unwrap_or_else(|| PathParameters::Ordered(vec![self.schema::<T>()]));
    }

    /// Sets the schema of the JSON body, which may be missing when it has no required field.
    pub(crate) fn body(&mut self, schema: &Value) {
        let required = schema.pointer("/required/0").is_some();
        let body = json!({ "required": required, "content": { "application/json": { "schema": schema } } });

        self.members.insert(String::from("requestBody"), body);
    }

    /// The Operation Object, with the names of the parameters of the path; `None` when the handler does not take them.
    pub(super) fn finish(mut self, names: &[&str]) -> Option<Map<String, Value>> {
        let mut parameters = self.path.named(names)?;
        parameters.append(&mut self.parameters);
        let failure = self.problem("Any other error");
        self.responses.insert(String::from("default"), failure);
        self.members.insert(String::from("parameters"), parameters.into());
        self.members.insert(String::from("responses"), self.responses.into());

        Some(self.members)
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

    /// The parameters of a path that has these names, `None` when it has others.
    fn named(&self, names: &[&str]) -> Option<Vec<Value>> {
        if names.len() != self.len() {
            return None;
        }

        names.iter().enumerate().map(|(place, name)| Some(in_path(name, self.schema(place, name)?))).collect()
    }

    /// The schema of the parameter at a place of the path.
    fn schema(&self, place: usize, name: &str) -> Option<&Value> {
        match self {
            Self::Ordered(schemas) => schemas.get(place),
            Self::Named(fields) => fields.get(name),
        }
    }
}

fn in_path(name: &str, schema: &Value) -> Value {
    json!({ "name": name, "in": "path", "required": true, "schema": schema })
}

fn reason(status: StatusCode) -> &'static str {
    status.canonical_reason().unwrap_or("Answer")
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
                "errors": {
                    "type": "object",
                    "description": "The messages of each wrong field of a 422.",
                    "additionalProperties": { "type": "array", "items": { "type": "string" } }
                }
            }
        })
    }
}
