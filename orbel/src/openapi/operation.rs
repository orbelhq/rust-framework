use std::borrow::Cow;
use std::collections::VecDeque;

use http::StatusCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::{Map, Value, json};

/// The description of one route in the `OpenAPI` document, which the extractors and the answer of its handler fill in.
///
/// ```
/// use orbel::openapi::Operation;
/// use orbel::{FromRequest, Request, Result};
/// use serde_json::json;
///
/// struct Language(Option<String>);
///
/// impl FromRequest for Language {
///     async fn from_request(request: &mut Request) -> Result<Self> {
///         Ok(Self(request.header("accept-language").map(str::to_owned)))
///     }
///
///     fn describe(operation: &mut Operation<'_>) {
///         operation.parameter(json!({ "name": "Accept-Language", "in": "header", "schema": { "type": "string" } }));
///     }
/// }
/// ```
#[derive(Debug)]
pub struct Operation<'document> {
    schemas: &'document mut SchemaGenerator,
    /// The schemas of the parameters of the path, in the order of the handler.
    path: VecDeque<Value>,
    parameters: Vec<Value>,
    responses: Map<String, Value>,
    members: Map<String, Value>,
}

impl<'document> Operation<'document> {
    pub(super) fn new(schemas: &'document mut SchemaGenerator) -> Self {
        Self { schemas, path: VecDeque::new(), parameters: Vec::new(), responses: Map::new(), members: Map::new() }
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

    /// Adds the schema of the next parameter of the path, whose name the route knows.
    pub(crate) fn path_parameter(&mut self, schema: Value) {
        self.path.push_back(schema);
    }

    /// Sets the schema of the JSON body, which may be missing when it has no required field.
    pub(crate) fn body(&mut self, schema: &Value) {
        let required = schema.pointer("/required/0").is_some();
        let body = json!({ "required": required, "content": { "application/json": { "schema": schema } } });

        self.members.insert(String::from("requestBody"), body);
    }

    /// The Operation Object, with the names of the parameters of the path.
    pub(super) fn finish<'name>(mut self, names: impl Iterator<Item = &'name str>) -> Map<String, Value> {
        let path = names.zip(self.path.drain(..)).map(|(name, schema)| in_path(name, &schema));
        let parameters: Vec<Value> = path.chain(self.parameters.drain(..)).collect();
        let failure = self.problem("Any other error");
        self.responses.insert(String::from("default"), failure);
        self.members.insert(String::from("parameters"), parameters.into());
        self.members.insert(String::from("responses"), self.responses.into());
        self.members
    }

    fn problem(&mut self, description: &str) -> Value {
        let schema = self.schema::<ProblemDetails>();

        json!({ "description": description, "content": { "application/problem+json": { "schema": schema } } })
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
