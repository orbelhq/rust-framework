//! The versions that a client should leave.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, Problem, Resource, Result, RouteError, Routes, StatusCode, get};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

async fn show() -> Resource<&'static str> {
    Resource("Ada")
}

async fn fail() -> Result<Resource<&'static str>> {
    Err(Problem::new(StatusCode::CONFLICT, "Taken."))
}

/// Three versions of the same routes.
fn app() -> App {
    let routes = || Routes::new([get("/", show), get("/user", show), get("/failure", fail)]);

    App::new(Config::default()).version(1, |_| routes()).version(2, |_| routes()).version(11, |_| routes())
}

#[tokio::test]
async fn announces_the_end_of_a_version() -> Test {
    let app = app().deprecate(1, "2026-12-20", Some("2027-07-01")).deprecate(2, "2026-12-21", None);
    let client = Client::of(app.build()?);
    let headers = [
        ("/v1/user", Some("@1797724800"), Some("Thu, 01 Jul 2027 00:00:00 GMT")),
        ("/v1", Some("@1797724800"), Some("Thu, 01 Jul 2027 00:00:00 GMT")),
        ("/v1/failure", Some("@1797724800"), Some("Thu, 01 Jul 2027 00:00:00 GMT")),
        ("/v2/user", Some("@1797811200"), None),
        ("/v11/user", None, None),
    ];

    for (path, deprecation, sunset) in headers {
        let answer = client.get(path).await?;
        assert_eq!((answer.header("deprecation"), answer.header("sunset")), (deprecation, sunset), "{path}");
    }

    Ok(())
}

/// The `Link` of a deprecated version, in its answers.
async fn link(
    page: &'static str,
    sunset: Option<&'static str>,
) -> std::result::Result<Option<String>, Box<dyn Error + Send + Sync>> {
    let app = app().deprecate(1, "2026-12-20", sunset).deprecate(2, "2026-12-20", None).deprecation_link(1, page);
    let client = Client::of(app.build()?);
    assert_eq!(client.get("/v2/user").await?.header("link"), None);

    Ok(client.get("/v1/user").await?.header("link").map(str::to_owned))
}

#[tokio::test]
async fn links_the_page_that_explains_the_end() -> Test {
    let page = "https://example.com/v2";

    assert_eq!(link(page, None).await?.as_deref(), Some("<https://example.com/v2>; rel=\"deprecation\""));
    assert_eq!(
        link(page, Some("2027-07-01")).await?.as_deref(),
        Some("<https://example.com/v2>; rel=\"deprecation sunset\"")
    );
    Ok(())
}

#[test]
fn refuses_a_link_that_leads_nowhere() {
    let deprecated = || app().deprecate(1, "2026-12-20", None);
    let pages = ["/changes", "https://example.com/>", "https://example.com/\"", "https://example.com/a b", ""];

    for page in pages {
        let refused = deprecated().deprecation_link(1, page).build();
        assert_eq!(refused.err(), Some(RouteError::Deprecation(1)), "{page}");
    }

    let current = deprecated().deprecation_link(2, "https://example.com/v3").build();
    assert_eq!(current.err(), Some(RouteError::Deprecation(2)));
}

#[test]
fn refuses_a_deprecation_that_makes_no_sense() {
    let missing = app().deprecate(3, "2026-12-20", None).build();
    let early = app().deprecate(1, "2026-12-20", Some("2026-12-19")).build();
    let message = "version 3 has no route to deprecate, a day not written as 2026-12-20, stops before it is \
                   deprecated, or links a page not written as https://...";

    let unknown = app().deprecate(1, "20/12/2026", None).build();
    let endless = app().deprecate(1, "2026-12-20", Some("soon")).build();

    for refused in [early, unknown, endless] {
        assert_eq!(refused.err(), Some(RouteError::Deprecation(1)));
    }

    assert_eq!(missing.err().map(|error| error.to_string()).as_deref(), Some(message));
}
