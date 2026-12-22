//! The middlewares: their order, and those that Orbel brings.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use orbel::axum::Extension;
use orbel::axum::extract::{ConnectInfo, Request, State};
use orbel::axum::middleware::{Next, from_fn, from_fn_with_state};
use orbel::axum::response::Response;
use orbel::testing::{Answer, Client};
use orbel::{
    Api, App, ClientIp, Config, HeaderValue, NoContent, Problem, Resource, Router, StatusCode, Throttle, cors,
};
use tower::ServiceExt;
use tower_http::cors::{Any, CorsLayer};

/// An origin that the API allows.
const APP: &str = "https://app.example.com";

type Test = Result<(), Box<dyn Error>>;

/// The names of the middlewares that ran, in their order.
#[derive(Debug, Clone, Default)]
struct Names(Vec<&'static str>);

/// Adds its name to the header `x-trail` of the answer, and to the trail that the handler reads.
async fn trailed(State(name): State<&'static str>, mut request: Request, next: Next) -> Response {
    request.extensions_mut().get_or_insert_default::<Names>().0.push(name);
    let mut response = next.run(request).await;
    response.headers_mut().append("x-trail", HeaderValue::from_static(name));
    response
}

async fn closed(ClientIp(client): ClientIp, _: Request, _: Next) -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, format!("{client} is closed."))
}

async fn trail(Extension(Names(names)): Extension<Names>) -> Resource<Vec<&'static str>> {
    Resource(names)
}

fn api(app: App) -> Result<Api, orbel::RouteError> {
    let closed = Router::new().get("/closed", trail).layer(from_fn(closed));
    let inner = Router::new().get("/trail", trail).merge(closed).layer(from_fn_with_state("inner", trailed));
    let routes = Router::new().nest("/admin", inner).get("/trail", trail);

    app.routes(routes.layer(from_fn_with_state("outer", trailed))).build()
}

fn app() -> App {
    App::new(Config::default())
}

async fn ask(app: App, method: &str, headers: &[(&'static str, &str)]) -> Result<Answer, Box<dyn Error>> {
    let mut request = http::Request::builder().method(method).uri("/trail");

    for (name, value) in headers {
        request = request.header(*name, *value);
    }

    Client::new(api(app)?).send(request.body(bytes::Bytes::new())?).await
}

#[tokio::test]
async fn runs_the_last_middleware_first() -> Test {
    let client =
        Client::new(api(app().layer(from_fn_with_state("second", trailed)).layer(from_fn_with_state("app", trailed)))?);
    let answer = client.get("/admin/trail").await?;

    assert_eq!(answer.body(), br#"{"data":["app","second","outer","inner"]}"#);
    assert_eq!(answer.header("x-trail"), Some("inner"));
    assert_eq!(client.get("/trail").await?.body(), br#"{"data":["app","second","outer"]}"#);
    assert_eq!(client.get("/missing").await?.header("x-trail"), Some("second"));
    assert_eq!(client.get("/health").await?.header("x-trail"), None);
    Ok(())
}

#[tokio::test]
async fn answers_the_problem_of_a_middleware() -> Test {
    let closed = Client::new(api(app())?).get("/admin/closed").await?;

    assert_eq!(closed.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(closed.at("/detail")?, "127.0.0.1 is closed.");
    assert_eq!(closed.header("x-trail"), Some("inner"));
    Ok(())
}

#[tokio::test]
async fn limits_the_requests_of_a_client() -> Test {
    let client = Client::new(api(app().layer(Throttle::new(1, Duration::from_hours(1_000_000))))?);
    let first = client.get("/trail").await?;
    let second = client.get("/trail").await?;

    assert_eq!((first.header("ratelimit-limit"), first.header("ratelimit-remaining")), (Some("1"), Some("0")));
    assert_eq!((first.status(), second.status()), (StatusCode::OK, StatusCode::TOO_MANY_REQUESTS));
    assert_eq!(second.header("retry-after"), second.header("ratelimit-reset"));
    assert_eq!(second.header("ratelimit-remaining"), Some("0"));
    Ok(())
}

fn limits(answer: &Answer) -> Vec<Option<String>> {
    ["ratelimit-limit", "ratelimit-remaining"].map(|name| answer.header(name).map(str::to_owned)).to_vec()
}

/// The limit that two answers show, of an API that lets `outer` requests in, and `inner` ones to its route.
async fn shown(outer: u32, inner: u32) -> Result<[Vec<Option<String>>; 2], Box<dyn Error>> {
    let window = Duration::from_hours(1_000_000);
    let routes = Router::new().get("/", async || NoContent).layer(Throttle::new(inner, window));
    let client = Client::new(app().routes(routes).layer(Throttle::new(outer, window)).build()?);

    let first = client.get("/").await?;
    let second = client.get("/").await?;

    Ok([limits(&first), limits(&second)])
}

#[tokio::test]
async fn shows_the_limit_that_the_client_reaches_first() -> Test {
    let texts = |limit: &str, remaining: &str| vec![Some(limit.to_owned()), Some(remaining.to_owned())];

    assert_eq!(shown(9, 1).await?, [texts("1", "0"), texts("1", "0")]);
    assert_eq!(shown(1, 9).await?, [texts("1", "0"), texts("1", "0")]);
    assert_eq!(shown(9, 3).await?, [texts("3", "2"), texts("3", "1")]);
    Ok(())
}

#[tokio::test]
async fn counts_the_client_that_a_trusted_proxy_names() -> Test {
    let config = Config { trusted_proxies: vec!["10.0.0.1/32".parse()?], ..Config::default() };
    let api = api(App::new(config).layer(Throttle::new(1, Duration::from_hours(1_000_000))))?;
    let peer: SocketAddr = "10.0.0.1:4000".parse()?;

    for client in ["203.0.113.1", "203.0.113.2"] {
        let request = Request::get("/trail").header("x-forwarded-for", client).extension(ConnectInfo(peer));
        let answer = api.clone().into_service().oneshot(request.body(String::new().into())?).await?;
        assert_eq!(answer.status(), StatusCode::OK);
    }

    Ok(())
}

#[tokio::test]
async fn lets_the_listed_origins_read_every_answer() -> Test {
    let layer = cors([HeaderValue::from_static(APP)]);
    let allowed = ask(app().layer(layer), "GET", &[("origin", "https://app.example.com")]).await?;

    assert_eq!(allowed.header("access-control-allow-origin"), Some("https://app.example.com"));
    assert_eq!(allowed.header("access-control-allow-credentials"), None);
    assert!(allowed.header("access-control-expose-headers").is_some_and(|names| names.contains("etag")));
    Ok(())
}

#[tokio::test]
async fn gives_no_right_to_another_origin() -> Test {
    let layer = cors([HeaderValue::from_static(APP)]);
    let refused = ask(app().layer(layer), "GET", &[("origin", "https://evil.example.com")]).await?;

    assert_eq!(refused.status(), StatusCode::OK);
    assert!(refused.header("vary").is_some_and(|names| names.contains("origin")));
    assert_eq!(refused.header("access-control-allow-origin"), None);
    Ok(())
}

/// The answer to a browser that asks whether `https://app.example.com` may send a `PATCH`.
async fn preflight(layer: CorsLayer) -> Result<Answer, Box<dyn Error>> {
    let headers = [
        ("origin", "https://app.example.com"),
        ("access-control-request-method", "PATCH"),
        ("access-control-request-headers", "content-type"),
    ];

    ask(app().layer(layer), "OPTIONS", &headers).await
}

#[tokio::test]
async fn answers_a_preflight_request() -> Test {
    let answer = preflight(cors([HeaderValue::from_static(APP)]).allow_credentials(true)).await?;

    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.header("access-control-allow-methods"), Some("PATCH"));
    assert_eq!(answer.header("access-control-allow-headers"), Some("content-type"));
    assert_eq!(answer.header("access-control-allow-credentials"), Some("true"));
    assert_eq!(answer.header("access-control-max-age"), Some("600"));
    Ok(())
}

#[tokio::test]
async fn gives_no_right_to_the_preflight_of_another_origin() -> Test {
    let answer = preflight(cors([HeaderValue::from_static("https://other.example.com")])).await?;

    assert_eq!(answer.header("access-control-allow-origin"), None);
    Ok(())
}

#[tokio::test]
async fn opens_a_public_api_to_any_origin() -> Test {
    let answer = ask(app().layer(cors(Any)), "GET", &[("origin", "https://a.dev")]).await?;

    assert_eq!(answer.header("access-control-allow-origin"), Some("*"));
    assert!(answer.header("vary").is_some_and(|names| !names.contains("origin")));
    Ok(())
}

/// The status of a request to this `Host`, in debug on `address`.
async fn in_debug(address: &str, host: &str) -> Result<StatusCode, Box<dyn Error>> {
    let config = Config { debug: true, address: address.parse()?, ..Config::default() };

    Ok(ask(App::new(config), "GET", &[("host", host)]).await?.status())
}

#[tokio::test]
async fn answers_localhost_only_in_debug() -> Test {
    for host in ["localhost:8000", "127.0.0.1", "[::1]:8000"] {
        assert_eq!(in_debug("127.0.0.1:8000", host).await?, StatusCode::OK, "{host}");
    }

    for host in ["evil.example.com", "192.0.2.1:8000", ""] {
        assert_eq!(in_debug("127.0.0.1:8000", host).await?, StatusCode::MISDIRECTED_REQUEST, "{host}");
    }

    Ok(())
}

#[tokio::test]
async fn answers_any_host_on_a_public_address_or_out_of_debug() -> Test {
    assert_eq!(in_debug("0.0.0.0:8000", "a.dev").await?, StatusCode::OK);
    assert_eq!(ask(app(), "GET", &[("host", "a.dev")]).await?.status(), StatusCode::OK);
    Ok(())
}
