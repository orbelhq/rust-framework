//! The hosts that the API answers.

use std::error::Error;

use http::Request;
use orbel::testing::Client;
use orbel::{App, Config, Resource, Routes, StatusCode, get};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// A configuration that lists `api.example.com` and an address.
fn listed() -> Result<Config, Box<dyn Error + Send + Sync>> {
    Ok(Config { hosts: vec!["api.example.com".parse()?, "2001:db8::1".parse()?], ..Config::default() })
}

fn debug() -> Config {
    Config { debug: true, address: ([0, 0, 0, 0], 8000).into(), ..Config::default() }
}

/// The status of a request, such as `GET /latest`, to this `Host`, with the same `Origin`.
async fn status(config: Config, host: &str, line: &str) -> Result<StatusCode, Box<dyn Error + Send + Sync>> {
    let latest = async || Resource("latest");
    let api = App::new(config).routes(|_| Routes::new([get("/latest", latest).mcp()])).build()?;
    let (method, path) = line.split_once(' ').ok_or("a line has a method and a path")?;
    let request = Request::builder().method(method).uri(path).header("host", host);
    let request = request.header("origin", format!("https://{host}")).header("content-type", "application/json");
    let message = br#"{ "jsonrpc": "2.0", "id": 1, "method": "ping" }"#;

    Ok(Client::of(api).send(request.body(message.as_slice().into())?).await?.status())
}

#[tokio::test]
async fn answers_its_hosts_on_any_port() -> Test {
    for host in
        ["api.example.com", "API.example.com:8443", "[2001:db8::1]:8000", "localhost:8000", "127.0.0.2", "[::1]"]
    {
        assert_eq!(status(listed()?, host, "GET /latest").await?, StatusCode::OK, "{host}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_another_host() -> Test {
    for host in ["example.com", "api.example.com.evil.dev", "evil.dev@api.example.com:80:", "192.0.2.1", ""] {
        assert_eq!(status(listed()?, host, "GET /latest").await?, StatusCode::MISDIRECTED_REQUEST, "{host}");
    }

    Ok(())
}

#[tokio::test]
async fn answers_only_localhost_in_debug_without_a_list() -> Test {
    assert_eq!(status(debug(), "localhost:8000", "GET /latest").await?, StatusCode::OK);
    assert_eq!(status(debug(), "evil.dev", "GET /latest").await?, StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(status(debug(), "evil.dev", "GET /openapi.json").await?, StatusCode::MISDIRECTED_REQUEST);
    Ok(())
}

#[tokio::test]
async fn answers_any_host_out_of_debug_without_a_list() -> Test {
    assert_eq!(status(Config::default(), "a.dev", "GET /latest").await?, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn answers_the_health_check_of_any_host() -> Test {
    assert_eq!(status(listed()?, "10.0.0.7", "GET /health").await?, StatusCode::OK);
    assert_eq!(status(listed()?, "10.0.0.7", "HEAD /health").await?, StatusCode::OK);
    assert_eq!(status(listed()?, "10.0.0.7", "POST /health").await?, StatusCode::METHOD_NOT_ALLOWED);
    Ok(())
}

#[tokio::test]
async fn takes_the_messages_of_the_pages_of_its_hosts() -> Test {
    assert_eq!(status(listed()?, "api.example.com", "POST /mcp").await?, StatusCode::OK);
    assert_eq!(status(Config::default(), "localhost:8000", "POST /mcp").await?, StatusCode::OK);
    assert_eq!(status(Config::default(), "rebound.dev", "POST /mcp").await?, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn refuses_two_hosts() -> Test {
    let api =
        App::new(Config::default()).routes(|_| Routes::new([get("/latest", async || Resource("latest"))])).build()?;
    let request = Request::get("/latest").header("host", "api.example.com").header("host", "evil.dev");

    assert_eq!(Client::of(api).send(request.body("".into())?).await?.status(), StatusCode::BAD_REQUEST);
    Ok(())
}
