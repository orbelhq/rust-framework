//! The versions that a client should leave.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, Problem, Resource, Result, RouteError, Routes, StatusCode, get};

type Test = std::result::Result<(), Box<dyn Error>>;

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

#[test]
fn refuses_a_deprecation_that_makes_no_sense() {
    let missing = app().deprecate(3, "2026-12-20", None).build();
    let early = app().deprecate(1, "2026-12-20", Some("2026-12-19")).build();
    let message =
        "version 3 has no route to deprecate, a day not written as 2026-12-20, or stops before it is deprecated";

    let unknown = app().deprecate(1, "20/12/2026", None).build();
    let endless = app().deprecate(1, "2026-12-20", Some("soon")).build();

    for refused in [early, unknown, endless] {
        assert_eq!(refused.err(), Some(RouteError::Deprecation(1)));
    }

    assert_eq!(missing.err().map(|error| error.to_string()).as_deref(), Some(message));
}
