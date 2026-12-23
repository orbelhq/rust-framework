//! The middlewares: their order, and those that Orbel brings.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use orbel::axum::Extension;
use orbel::axum::body::Body;
use orbel::axum::extract::{ConnectInfo, Request, State};
use orbel::axum::middleware::{Next, from_fn, from_fn_with_state};
use orbel::axum::response::Response;
use orbel::testing::{Answer, Client};
use orbel::{
    Api, App, ClientIp, Config, HeaderValue, NoContent, Problem, Resource, Routes, StatusCode, Throttle, cors, get,
};
use tower::ServiceExt;
use tower_http::cors::{Any, CorsLayer};

/// An origin that the API allows.
const APP: &str = "https://app.example.com";

type Test = Result<(), Box<dyn Error + Send + Sync>>;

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
    let closed = Routes::new([get("/closed", trail).layer(from_fn(closed))]);
    let inner = Routes::new([get("/trail", trail)]).group("", closed).layer(from_fn_with_state("inner", trailed));
    let routes = Routes::new([]).group("/admin", inner).group("", Routes::new([get("/trail", trail)]));

    app.routes(|_| routes.layer(from_fn_with_state("outer", trailed))).build()
}

fn app() -> App {
    App::new(Config::default())
}

async fn ask(app: App, method: &str, headers: &[(&'static str, &str)]) -> Result<Answer, Box<dyn Error + Send + Sync>> {
    let mut request = http::Request::builder().method(method).uri("/trail");

    for (name, value) in headers {
        request = request.header(*name, *value);
    }

    Client::of(api(app)?).send(request.body(bytes::Bytes::new())?).await
}

#[tokio::test]
async fn runs_the_first_middleware_outermost() -> Test {
    let client =
        Client::of(api(app().layer(from_fn_with_state("app", trailed)).layer(from_fn_with_state("second", trailed)))?);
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
    let closed = Client::of(api(app())?).get("/admin/closed").await?;

    assert_eq!(closed.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(closed.at("/detail")?, "127.0.0.1 is closed.");
    assert_eq!(closed.header("x-trail"), Some("inner"));
    Ok(())
}

#[tokio::test]
async fn limits_the_requests_of_a_client() -> Test {
    let client = Client::of(api(app().layer(Throttle::new(1, Duration::from_hours(1_000_000))))?);
    let first = client.get("/trail").await?;
    let second = client.get("/trail").await?;
    let left = format!("\"1-per-3600000000s\";a=0;w={}", second.header("retry-after").unwrap_or_default());

    assert_eq!((first.status(), second.status()), (StatusCode::OK, StatusCode::TOO_MANY_REQUESTS));
    assert_eq!(first.header("ratelimit-policy"), Some("\"1-per-3600000000s\";q=1;w=3600000000"));
    assert_eq!(second.header("ratelimit-policy"), first.header("ratelimit-policy"));
    assert_eq!(second.header("ratelimit"), Some(left.as_str()));
    Ok(())
}

/// The quota of each limit that an answer lists, then what is left of it.
fn limits(answer: &http::HeaderMap) -> String {
    let listed = |name| answer.get_all(name).iter().filter_map(|limit| limit.to_str().ok()?.split(';').nth(1));

    listed("ratelimit-policy").chain(listed("ratelimit")).collect::<Vec<_>>().join(" ")
}

/// The limits that two answers list, of an API that lets `outer` requests in, and `inner` ones to its route.
async fn shown(outer: u32, inner: u32) -> Result<[String; 2], Box<dyn Error + Send + Sync>> {
    let window = Duration::from_hours(1_000_000);
    let routes = Routes::new([get("/", async || NoContent).layer(Throttle::new(inner, window))]);
    let api = app().routes(|_| routes).layer(Throttle::new(outer, window)).build()?;
    let ask = || async {
        let request = Request::get("/").extension(ConnectInfo(SocketAddr::from(([10, 0, 0, 1], 4000))));

        Ok::<_, Box<dyn Error + Send + Sync>>(limits(
            api.clone().into_service().oneshot(request.body(Body::empty())?).await?.headers(),
        ))
    };

    let first = ask().await?;

    Ok([first, ask().await?])
}

#[tokio::test]
async fn lists_every_limit_of_a_route() -> Test {
    assert_eq!(shown(9, 1).await?, ["q=1 q=9 a=0 a=8", "q=1 q=9 a=0 a=7"]);
    assert_eq!(shown(1, 9).await?, ["q=9 q=1 a=8 a=0", "q=1 a=0"]);
    assert_eq!(shown(3, 3).await?, ["q=3 a=2", "q=3 a=1"]);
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
    assert!(allowed.header("access-control-expose-headers").is_some_and(|names| names.contains("idempotent-replayed")));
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
async fn preflight(layer: CorsLayer) -> Result<Answer, Box<dyn Error + Send + Sync>> {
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
