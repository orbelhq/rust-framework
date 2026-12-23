//! The versions of a resource: the `ETag` of a write, and the `If-Match` of the next one.

use std::error::Error;

use orbel::axum::extract::FromRequestParts;
use orbel::axum::response::{IntoResponse, Response};
use orbel::openapi::{Describe, Operation};
use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, Created, NoContent, Path, Precondition, Resource, Result, RouteError, Routes, StatusCode, StoreError,
    Versioned, delete, get, header, patch, post, put,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Serialize, JsonSchema)]
struct Book {
    id: i64,
    title: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Receipt {
    id: i64,
}

const EMMA: Book = Book { id: 1, title: "Emma" };

async fn show(Path(_): Path<i64>) -> Resource<Book> {
    Resource(EMMA)
}

async fn change(Path(_): Path<i64>, precondition: Precondition) -> Result<Resource<Book>> {
    precondition.check(&EMMA)?;

    Ok(Resource(EMMA))
}

async fn create() -> Created<Book> {
    Created::new(EMMA)
}

/// Creates a book under the path of another one, where no `GET` shows it.
async fn copy(Path(_): Path<i64>) -> Created<Book> {
    Created::new(EMMA)
}

/// Creates a book whose address is not under the path of the request.
async fn import() -> Created<Book> {
    Created::at("/books/1", EMMA)
}

async fn sell(Path(_): Path<i64>) -> Resource<Receipt> {
    Resource(Receipt { id: 1 })
}

/// A write that shows no resource of a `GET`, but gives its version.
async fn close(Path(_): Path<i64>) -> Versioned<Resource<&'static str>> {
    Versioned { version: 2, answer: Resource("closed") }
}

/// An answer that creates a book, `201`, or shows the one that is there, `200`.
struct Shelved(Book);

impl Describe for Shelved {
    fn describe(operation: &mut Operation<'_>) {
        Created::<Book>::describe(operation);
        Resource::<Book>::describe(operation);
    }
}

impl IntoResponse for Shelved {
    fn into_response(self) -> Response {
        Resource(self.0).into_response()
    }
}

async fn shelve() -> Shelved {
    Shelved(EMMA)
}

async fn remove(Path(_): Path<i64>) -> NoContent {
    NoContent
}

fn books() -> Routes {
    let book = Routes::new([
        get("", show),
        patch("", change).require_precondition(),
        put("", show),
        delete("", remove),
        post("/sales", sell),
        post("/close", close),
        post("/copies", copy),
        get("/loan", show),
        post("/loan", show),
        delete("/loan", show),
    ]);
    let imports = Routes::new([get("/{id}", show), post("", import)]);

    let shelf = Routes::new([get("/{id}", show), post("", shelve)]);

    Routes::new([post("/books", create)]).group("/shelf", shelf).group("/books/{id}", book).group("/imports", imports)
}

fn client() -> std::result::Result<Client, RouteError> {
    App::new(Config::default()).version(1, |_| books()).build().map(Client::of)
}

async fn send(if_match: Option<&str>, method: &str, path: &str) -> Outcome<Answer> {
    let request = http::Request::builder().method(method).uri(path);
    let request = if_match.into_iter().fold(request, |request, tag| request.header(header::IF_MATCH, tag));

    client()?.send(request.body(bytes::Bytes::new())?).await
}

/// The headers that the document gives to the success of a route.
fn headers(paths: &Value, path: &str, method: &str) -> Vec<String> {
    let responses = paths.get(path).and_then(|path| path.get(method)?.get("responses")?.as_object());
    let headers = responses.into_iter().flatten().filter_map(|(_, response)| response.get("headers")?.as_object());

    headers.flatten().map(|(name, _)| name.clone()).collect()
}

#[test]
fn describes_the_headers_of_a_success() -> Outcome<()> {
    let client = client()?;
    let paths = client.api().openapi().get("paths").ok_or("no paths")?;
    let none: [&str; 0] = [];

    assert_eq!(headers(paths, "/v1/books/{id}", "get"), ["ETag"]);
    assert_eq!(headers(paths, "/v1/books/{id}", "patch"), ["ETag"]);
    assert_eq!(headers(paths, "/v1/books", "post"), ["Location", "ETag"]);
    assert_eq!(headers(paths, "/v1/books/{id}/close", "post"), ["ETag"]);
    assert_eq!(headers(paths, "/v1/books/{id}/copies", "post"), ["Location"]);
    assert_eq!(headers(paths, "/v1/books/{id}/sales", "post"), none);
    assert_eq!(headers(paths, "/v1/books/{id}", "delete"), none);
    Ok(())
}

/// Only its handler knows the version of what a `POST` or a `DELETE` shows.
#[tokio::test]
async fn gives_no_digest_to_the_200_of_a_post_or_a_delete() -> Outcome<()> {
    let client = client()?;
    let paths = client.api().openapi().get("paths").ok_or("no paths")?;
    let none: [&str; 0] = [];

    assert_eq!(headers(paths, "/v1/books/{id}/loan", "post"), none);
    assert_eq!(headers(paths, "/v1/books/{id}/loan", "delete"), none);
    assert_eq!(headers(paths, "/v1/shelf", "post"), ["Location", "ETag"]);
    assert_eq!(send(None, "POST", "/v1/books/1/loan").await?.header("etag"), None);
    assert_eq!(send(None, "DELETE", "/v1/books/1/loan").await?.header("etag"), None);
    assert_eq!(send(None, "POST", "/v1/shelf").await?.header("etag"), None);
    Ok(())
}

#[tokio::test]
async fn gives_a_write_the_tag_of_the_resource_that_it_shows() -> Outcome<()> {
    let read = send(None, "GET", "/v1/books/1").await?;
    let tag = read.header("etag").ok_or("no tag")?;
    let changed = send(Some(tag), "PATCH", "/v1/books/1").await?;

    assert_eq!((changed.status(), changed.header("etag")), (StatusCode::OK, Some(tag)));
    assert_eq!(send(None, "PUT", "/v1/books/1").await?.header("etag"), Some(tag));
    assert_eq!(send(None, "POST", "/v1/books").await?.header("etag"), Some(tag));
    assert_eq!(send(None, "POST", "/v1/books/1/close").await?.header("etag"), Some("\"2\""));
    Ok(())
}

/// The tag would be that of an address, or of a resource, that the client does not write next.
#[tokio::test]
async fn gives_no_tag_to_another_write() -> Outcome<()> {
    assert_eq!(send(None, "POST", "/v1/imports").await?.header("etag"), None);
    assert_eq!(send(None, "POST", "/v1/books/1/sales").await?.header("etag"), None);
    assert_eq!(send(None, "DELETE", "/v1/books/1").await?.header("etag"), None);
    assert_eq!(send(Some("\"old\""), "PATCH", "/v1/books/1").await?.header("etag"), None);
    Ok(())
}

/// It asks to write nothing over a resource that is there.
#[tokio::test]
async fn refuses_an_if_none_match_that_nobody_checks() -> Outcome<()> {
    let checked = http::Request::patch("/v1/books/1").header(header::IF_MATCH, "*");
    let checked = checked.header(header::IF_NONE_MATCH, "\"old\"").body(bytes::Bytes::new())?;
    let refused = http::Request::put("/v1/books/1").header(header::IF_NONE_MATCH, "*").body(bytes::Bytes::new())?;

    assert_eq!(client()?.send(refused).await?.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(client()?.send(checked).await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn refuses_an_if_match_that_nobody_checks() -> Outcome<()> {
    let refused = send(Some("\"1\""), "DELETE", "/v1/books/1").await?;

    assert_eq!(refused.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(
        refused.at("/detail")?,
        "This route checks neither If-Match nor If-None-Match: send the request without them."
    );
    assert_eq!(send(None, "DELETE", "/v1/books/1").await?.status(), StatusCode::NO_CONTENT);
    assert_eq!(send(Some("\"1\""), "GET", "/v1/books/1").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn requires_the_version_that_the_client_read() -> Outcome<()> {
    let refused = send(None, "PATCH", "/v1/books/1").await?;
    let client = client()?;
    let parameter =
        |place: usize| client.api().openapi().pointer(&format!("/paths/~1v1~1books~1{{id}}/patch/parameters/{place}"));

    assert_eq!(refused.status(), StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(refused.at("/detail")?, "Send If-Match with the ETag that a GET of the resource gives.");
    assert_eq!(parameter(1).and_then(|header| header.get("required")), Some(&json!(true)));
    assert_eq!(parameter(2).and_then(|header| header.get("required")), None);
    Ok(())
}

#[test]
fn requires_a_version_only_where_the_handler_checks_it() {
    let routes = Routes::new([delete("/books/{id}", remove).require_precondition()]);
    let refused = App::new(Config::default()).routes(|_| routes).build().err();

    assert_eq!(refused, Some(RouteError::Precondition("DELETE /books/{id}".into())));
}

/// The answer of a resource that has this version.
async fn versioned(version: &'static str) -> Outcome<Answer> {
    let show = move || async move { Versioned { version, answer: Resource("Ada") } };
    let client = Client::of(App::new(Config::default()).routes(|_| Routes::new([get("/", show)])).build()?);

    client.get("/").await
}

#[tokio::test]
async fn shows_the_version_of_an_aggregate() -> Outcome<()> {
    let created = Versioned { version: 3, answer: Created::at("/orders/1", "Ada") }.into_response();

    assert_eq!(created.headers().get("etag").map(http::HeaderValue::as_bytes), Some(b"\"3\"".as_slice()));
    assert_eq!(versioned("a,b").await?.header("etag"), Some("\"a,b\""));
    assert_eq!(versioned("a,b").await?.body(), br#"{"data":"Ada"}"#);

    for wrong in ["a b", "a\"b", "é", "a-gzip"] {
        assert_eq!(versioned(wrong).await?.status(), StatusCode::INTERNAL_SERVER_ERROR, "{wrong}");
    }

    Ok(())
}

/// What the version `a,b` says to this `If-Match`.
async fn checked(if_match: &str) -> Outcome<std::result::Result<(), StoreError>> {
    let mut parts = http::Request::builder().header(header::IF_MATCH, if_match).body(())?.into_parts().0;
    let precondition = <Precondition as FromRequestParts<()>>::from_request_parts(&mut parts, &());

    Ok(precondition.await?.version().pass(&"a,b"))
}

#[tokio::test]
async fn checks_the_version_of_an_aggregate() -> Outcome<()> {
    for current in ["\"a,b\"", "\"1\", \"a,b\"", "\"a,b\" ,\"1\"", "*"] {
        assert!(checked(current).await?.is_ok(), "{current}");
    }

    for outdated in ["\"a\"", "a,b", "W/\"a,b\"", "\"b\", \"a\"", "\"x\"a,b\"\""] {
        assert!(matches!(checked(outdated).await?, Err(StoreError::Outdated(_))), "{outdated}");
    }

    Ok(())
}
