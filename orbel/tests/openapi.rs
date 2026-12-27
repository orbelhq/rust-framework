//! The document of an API, written from the types of its handlers.

use std::convert::Infallible;
use std::error::Error;
use std::future::ready;

use orbel::axum::extract::FromRequestParts;
use orbel::axum::http::request::Parts;
use orbel::axum::response::{IntoResponse, Response};
use orbel::openapi::{Describe, Operation};
use orbel::testing::Client;
use orbel::{
    Api, App, Config, Created, Json, NoContent, Page, Paging, Patch, Path, Precondition, Query, Resource, Result,
    Routes, StatusCode, delete, get, post,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Sort {
    Name,
    #[serde(rename = "-id")]
    NewestFirst,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListTickets {
    #[schemars(length(max = 80))]
    name: Option<String>,
    sort: Sort,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct WriteTicket {
    #[schemars(email)]
    email: String,
    #[serde(default)]
    #[schemars(url)]
    site: Patch<String>,
    #[schemars(range(min = 1, max = 9))]
    seats: Option<u32>,
    #[serde(rename = "type", default)]
    #[schemars(length(max = 3))]
    kinds: Vec<Kind>,
    /// The ticket that this one replaces.
    replaces: Option<Box<Replaced>>,
}

/// A type with a schema of its own.
#[derive(Debug, Deserialize, JsonSchema)]
struct Kind(String);

/// A type that contains itself.
#[derive(Debug, Deserialize, JsonSchema)]
struct Replaced {
    id: u64,
    replaces: Option<Box<Self>>,
}

/// The public JSON of a ticket.
#[derive(Serialize, JsonSchema)]
struct TicketResponse {
    id: u64,
    seat: Option<String>,
}

/// An extractor that asks for a header.
struct Shop;

impl<S: Sync> FromRequestParts<S> for Shop {
    type Rejection = Infallible;

    fn from_request_parts(_: &mut Parts, _: &S) -> impl Future<Output = std::result::Result<Self, Infallible>> {
        ready(Ok(Self))
    }
}

impl Describe for Shop {
    fn describe(operation: &mut Operation<'_>) {
        operation.parameter(json!({ "name": "X-Shop", "in": "header", "schema": { "type": "string" } }));
    }
}

const fn ticket(id: u64) -> TicketResponse {
    TicketResponse { id, seat: None }
}

async fn list(Query(query): Query<ListTickets>, paging: Paging, _: Shop) -> Result<Page<TicketResponse>> {
    Ok(Page::cut(vec![ticket(query.name.map_or(0, |_| 1) + query.sort as u64)], paging))
}

async fn create(Json(input): Json<WriteTicket>) -> Result<Created<Value>> {
    let kinds: Vec<String> = input.kinds.into_iter().map(|Kind(kind)| kind).collect();
    let replaced = input.replaces.map(|ticket| (ticket.id, ticket.replaces.is_some()));
    let read = json!([input.email, input.site == Patch::Keep, input.seats, kinds, replaced]);

    Ok(Created::new(json!({ "id": 1, "read": read })))
}

async fn show(Path(id): Path<u64>) -> Result<Resource<TicketResponse>> {
    Ok(Resource(ticket(id)))
}

async fn remove(Path(_): Path<u64>, _: Precondition) -> Result<NoContent> {
    Ok(NoContent)
}

async fn raw(Path(_): Path<String>) -> Response {
    NoContent.into_response()
}

fn api(debug: bool) -> std::result::Result<Api, orbel::RouteError> {
    let tickets =
        Routes::new([get("", list), post("", create), get("/{id}", show).require_session(), delete("/{id}", remove)]);
    let routes = Routes::new([]).group("/tickets", tickets);

    App::new(Config { name: "Tickets".into(), version: "2.1.0".into(), debug, ..Config::default() })
        .version(1, |_| routes)
        .routes(|_| Routes::new([get("/{file}/raw", raw)]))
        .build()
}

/// The part of the document that `pointer` names.
fn part(pointer: &str) -> std::result::Result<Value, Box<dyn Error + Send + Sync>> {
    Ok(api(false)?.openapi().pointer(pointer).cloned().ok_or_else(|| format!("nothing at {pointer}"))?)
}

#[test]
fn names_the_api_and_its_operations() -> Test {
    assert_eq!(part("/openapi")?, "3.1.0");
    assert_eq!(part("/info")?, json!({ "title": "Tickets", "version": "2.1.0" }));
    assert_eq!(part("/paths/~1v1~1tickets~1{id}/delete/operationId")?, "delete_v1_tickets_id");
    Ok(())
}

#[test]
fn describes_the_body() -> Test {
    let schema = "/paths/~1v1~1tickets/post/requestBody/content/application~1json/schema";
    let kind = json!({ "type": "string", "description": "A type with a schema of its own." });
    let properties = json!({
        "email": { "type": "string", "format": "email" },
        "site": { "type": ["string", "null"], "format": "uri" },
        "seats": { "type": "integer", "format": "uint32", "minimum": 1, "maximum": 9 },
        "type": { "type": "array", "items": kind, "maxItems": 3 },
    });

    for (name, field) in properties.as_object().into_iter().flatten() {
        assert_eq!(part(&format!("{schema}/properties/{name}"))?, *field);
    }

    assert_eq!(part(&format!("{schema}/required"))?, json!(["email"]));
    assert_eq!(part("/paths/~1v1~1tickets/post/requestBody/required")?, true);
    Ok(())
}

#[test]
fn describes_an_input_that_contains_itself() -> Test {
    let again = json!({ "anyOf": [{ "$ref": "#/components/schemas/Replaced" }] });

    let body = part("/paths/~1v1~1tickets/post/requestBody/content/application~1json/schema")?;

    assert_eq!(part("/components/schemas/Replaced/properties/replaces")?, again);
    assert_eq!(body.pointer("/properties/replaces/description"), Some(&json!("The ticket that this one replaces.")));
    assert_eq!(body.get("components"), None);
    Ok(())
}

#[test]
fn describes_the_parameters() -> Test {
    let sort = json!({ "type": "string", "enum": ["name", "-id"] });
    let name = json!({ "type": "string", "maxLength": 80 });
    let page = json!({ "type": "integer", "minimum": 1, "maximum": 1_000_000_000, "default": 1 });
    let size = json!({ "type": "integer", "minimum": 1, "maximum": 100, "default": 20 });
    let expected = json!([
        { "name": "name", "in": "query", "required": false, "schema": name },
        { "name": "sort", "in": "query", "required": true, "schema": sort },
        { "name": "page", "in": "query", "schema": page },
        { "name": "per_page", "in": "query", "schema": size },
        { "name": "X-Shop", "in": "header", "schema": { "type": "string" } }
    ]);

    assert_eq!(part("/paths/~1v1~1tickets/get/parameters")?, expected);
    Ok(())
}

#[test]
fn names_the_parameters_of_the_path() -> Test {
    let number = json!({ "type": "integer", "minimum": 0 });
    let member = part("/paths/~1v1~1tickets~1{id}/get/parameters")?;

    assert_eq!(member, json!([{ "name": "id", "in": "path", "required": true, "schema": number }]));
    Ok(())
}

/// The statuses that an operation answers.
fn statuses(operation: &str) -> std::result::Result<Vec<String>, Box<dyn Error + Send + Sync>> {
    let responses = part(&format!("{operation}/responses"))?;

    Ok(responses.as_object().into_iter().flatten().map(|(status, _)| status.clone()).collect())
}

#[test]
fn describes_the_answers() -> Test {
    let shown = part("/paths/~1v1~1tickets~1{id}/get/responses/200/content/application~1json/schema")?;
    let ticket = json!({ "$ref": "#/components/schemas/TicketResponse" });

    assert_eq!(shown, json!({ "type": "object", "properties": { "data": ticket }, "required": ["data"] }));
    assert_eq!(part("/components/schemas/TicketResponse/properties/id/type")?, "integer");
    assert_eq!(part("/paths/~1v1~1tickets~1{id}/get/responses/404/description")?, "Not Found");
    assert_eq!(part("/paths/~1v1~1tickets/post/responses/400/description")?, "Bad Request");
    assert_eq!(part("/components/schemas/Problem/required")?, json!(["type", "title", "status"]));
    assert_eq!(part("/paths/~1v1~1tickets~1{id}/get/security")?, json!([{ "Session": [] }]));
    Ok(())
}

#[test]
fn lists_the_statuses_of_each_operation() -> Test {
    assert_eq!(statuses("/paths/~1v1~1tickets/get")?, ["200", "400", "422", "default"]);
    assert_eq!(statuses("/paths/~1v1~1tickets/post")?, ["201", "400", "422", "default"]);
    assert_eq!(statuses("/paths/~1v1~1tickets~1{id}/get")?, ["200", "401", "404", "default"]);
    assert_eq!(statuses("/paths/~1v1~1tickets~1{id}/delete")?, ["204", "404", "412", "default"]);
    assert_eq!(statuses("/paths/~1{file}~1raw/get")?, ["200", "404", "default"]);
    Ok(())
}

#[tokio::test]
async fn shows_the_document_in_debug_only() -> Test {
    let shown =
        Client::of(api(true)?).with_header("accept-version".parse()?, "1".parse()?).get("/openapi.json").await?;

    assert_eq!(shown.json::<Value>()?, *api(true)?.openapi());
    assert_eq!(shown.at("/paths/~1openapi.json")?, Value::Null);
    assert_eq!(Client::of(api(false)?).get("/openapi.json").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn answers_the_routes_that_it_describes() -> Test {
    let client = Client::of(api(false)?);
    let created = client.post("/v1/tickets", &json!({ "email": "a@b.dev", "type": ["vip"] })).await?;

    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(client.get("/v1/tickets?sort=-id&name=a").await?.at("/data/0/id")?, 2);
    assert_eq!(client.get("/v1/tickets/7").await?.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(client.delete("/v1/tickets/7").await?.status(), StatusCode::NO_CONTENT);
    assert_eq!(client.get("/logo/raw").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}
