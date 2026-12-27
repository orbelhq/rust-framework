//! The compression of the answers.

use std::error::Error;
use std::io::Read;

use flate2::read::GzDecoder;
use orbel::axum::response::{IntoResponse, Response};
use orbel::testing::{Answer, Client};
use orbel::{App, Config, NoContent, Path, Precondition, Resource, Result, Routes, StatusCode, get, header, patch};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

async fn long() -> Resource<String> {
    Resource("Ada ".repeat(400))
}

async fn short() -> Resource<&'static str> {
    Resource("Ada")
}

async fn change(precondition: Precondition) -> Result<NoContent> {
    precondition.check(&"Ada ".repeat(400)).map(|()| NoContent)
}

/// An answer of 4 KB with the type that the path names.
async fn typed(Path((main, sub)): Path<(String, String)>) -> Response {
    ([(header::CONTENT_TYPE, format!("{main}/{sub}"))], "Ada ".repeat(1000)).into_response()
}

/// A client that sends these headers.
fn client(headers: &[(&str, &str)]) -> std::result::Result<Client, Box<dyn Error + Send + Sync>> {
    let routes = Routes::new([
        get("/long", long),
        patch("/long", change),
        get("/short", short),
        get("/types/{main}/{sub}", typed),
    ]);
    let client = Client::of(App::new(Config::default()).routes(|_| routes).build()?);

    headers.iter().try_fold(client, |client, (name, value)| Ok(client.with_header(name.parse()?, value.parse()?)))
}

fn unzipped(answer: &Answer) -> std::io::Result<String> {
    let mut text = String::new();
    GzDecoder::new(answer.body()).read_to_string(&mut text)?;

    Ok(text)
}

#[tokio::test]
async fn compresses_a_long_answer_for_a_client_that_takes_gzip() -> Test {
    let plain = client(&[])?.get("/long").await?;
    let zipped = client(&[("accept-encoding", "br, gzip;q=0.8")])?.get("/long").await?;

    assert_eq!((plain.header("content-encoding"), zipped.header("content-encoding")), (None, Some("gzip")));
    assert_eq!(unzipped(&zipped)?.as_bytes(), plain.body());
    assert!(zipped.body().len() < plain.body().len());
    assert!(plain.header("vary").is_some_and(|vary| vary.eq_ignore_ascii_case("accept-encoding")), "{plain:?}");
    Ok(())
}

#[tokio::test]
async fn leaves_the_other_answers_as_they_are() -> Test {
    let gzip = client(&[("accept-encoding", "gzip")])?;

    assert_eq!(gzip.get("/types/application/problem+json").await?.header("content-encoding"), Some("gzip"));
    for path in ["/short", "/types/image/png", "/types/text/event-stream"] {
        assert_eq!(gzip.get(path).await?.header("content-encoding"), None, "{path}");
    }

    let varies = async |path| -> std::result::Result<_, Box<dyn Error + Send + Sync>> {
        Ok(gzip.get(path).await?.header("vary").map(str::to_ascii_lowercase))
    };
    assert_eq!(varies("/short").await?.as_deref(), Some("accept-encoding"));
    assert_eq!(varies("/types/image/png").await?.as_deref(), Some("accept-version"));

    assert_eq!(client(&[("accept-encoding", "gzip;q=0")])?.get("/long").await?.header("content-encoding"), None);
    Ok(())
}

/// The tag of the long answer for a client that sends these headers.
async fn tag(headers: &[(&str, &str)]) -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    let client = client(headers)?;

    Ok(client.get("/long").await?.header("etag").ok_or("no tag")?.to_owned())
}

#[tokio::test]
async fn names_the_compressed_body_with_a_tag_of_its_own() -> Test {
    let (plain, zipped) = (tag(&[]).await?, tag(&[("accept-encoding", "gzip")]).await?);

    assert_eq!(zipped, format!("{}-gzip\"", plain.trim_end_matches('"')));
    Ok(())
}

#[tokio::test]
async fn takes_either_tag_of_the_same_state() -> Test {
    for tag in [tag(&[]).await?, tag(&[("accept-encoding", "gzip")]).await?] {
        let known = client(&[("if-none-match", &tag)])?.get("/long").await?;
        let written = client(&[("if-match", &tag)])?.patch("/long", &()).await?;

        assert_eq!((known.status(), known.header("etag")), (StatusCode::NOT_MODIFIED, Some(tag.as_str())));
        assert_eq!(known.header("vary"), client(&[])?.get("/long").await?.header("vary"));
        assert_eq!(written.status(), StatusCode::NO_CONTENT);
    }

    Ok(())
}
