//! The middlewares: their order, and those that Orbel brings.

use std::error::Error;
use std::net::IpAddr;
use std::time::Duration;

use orbel::testing::{Answer, Client};
use orbel::{
    Api, App, Config, Cors, FromRequest, Middleware, Next, Problem, Request, Resource, Response, Result, Router,
    StatusCode, Throttle, header,
};

type Test = std::result::Result<(), Box<dyn Error>>;

/// Adds its name to the header `x-trail` of the answer, and to the trail that the handler reads.
struct Trail(&'static str);

#[derive(Debug, Clone, Default)]
struct Names(Vec<&'static str>);

impl Middleware for Trail {
    async fn handle(&self, mut request: Request, next: Next<'_>) -> Result<Response> {
        request.extensions_mut().get_or_insert_default::<Names>().0.push(self.0);
        assert!(format!("{next:?}").starts_with("Next { layers: "));
        let mut response = next.run(request).await;
        response.headers_mut().append("x-trail", header::HeaderValue::from_static(self.0));
        Ok(response)
    }
}

struct Closed;

impl Middleware for Closed {
    async fn handle(&self, request: Request, _: Next<'_>) -> Result<Response> {
        Err(Problem::new(StatusCode::SERVICE_UNAVAILABLE, format!("{} is closed.", request.client())))
    }
}

impl FromRequest for Names {
    async fn from_request(request: &mut Request) -> Result<Self> {
        Ok(request.extensions().get::<Self>().cloned().unwrap_or_default())
    }
}

async fn trail((): (), Names(names): Names) -> Result<Resource<Vec<&'static str>>> {
    Ok(Resource(names))
}

fn api(app: App) -> std::result::Result<Api, orbel::RouteError> {
    let closed = Router::new(()).get("/closed", trail).middleware(Closed);
    let inner = Router::new(()).get("/trail", trail).middleware(Trail("inner")).merge(closed);

    app.routes(Router::new(()).middleware(Trail("outer")).nest("/admin", inner).get("/trail", trail)).build()
}

fn app() -> App {
    App::new(Config::default())
}

async fn ask(app: App, method: &str, headers: &[(&'static str, &str)]) -> std::result::Result<Answer, Box<dyn Error>> {
    let mut request = http::Request::builder().method(method).uri("/trail");

    for (name, value) in headers {
        request = request.header(*name, *value);
    }

    Client::new(api(app)?).send(request.body(bytes::Bytes::new())?).await
}

#[tokio::test]
async fn runs_the_first_middleware_outermost() -> Test {
    let client = Client::new(api(app().middleware(Trail("app")).middleware(Trail("second")))?);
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
    let client = Client::new(api(app().middleware(Throttle::new(1, Duration::from_hours(1_000_000))))?);
    let first = client.get("/trail").await?;
    let second = client.get("/trail").await?;

    assert_eq!((first.header("ratelimit-limit"), first.header("ratelimit-remaining")), (Some("1"), Some("0")));
    assert_eq!((first.status(), second.status()), (StatusCode::OK, StatusCode::TOO_MANY_REQUESTS));
    assert_eq!(second.header("retry-after"), second.header("ratelimit-reset"));
    assert_eq!(second.header("ratelimit-remaining"), Some("0"));
    Ok(())
}

#[tokio::test]
async fn counts_the_client_that_a_trusted_proxy_names() -> Test {
    let config = Config { trusted_proxies: vec!["10.0.0.1/32".parse()?], ..Config::default() };
    let api = api(App::new(config).middleware(Throttle::new(1, Duration::from_hours(1_000_000))))?;
    let peer: IpAddr = "10.0.0.1".parse()?;

    for client in ["203.0.113.1", "203.0.113.2"] {
        let request = http::Request::get("/trail").header("x-forwarded-for", client).body(String::new())?;
        assert_eq!(api.handle(request, peer).await.status(), StatusCode::OK);
    }

    Ok(())
}

#[tokio::test]
async fn lets_the_listed_origins_read_every_answer() -> Test {
    let cors = Cors::origins(["https://app.example.com"]);
    let allowed = ask(app().middleware(cors), "GET", &[("origin", "https://app.example.com")]).await?;

    assert_eq!(allowed.header("access-control-allow-origin"), Some("https://app.example.com"));
    assert_eq!(allowed.header("access-control-allow-credentials"), None);
    assert!(allowed.header("access-control-expose-headers").is_some_and(|names| names.contains("ETag")));
    Ok(())
}

#[tokio::test]
async fn gives_no_right_to_another_origin() -> Test {
    let cors = Cors::origins(["https://app.example.com"]);
    let refused = ask(app().middleware(cors), "GET", &[("origin", "https://evil.example.com")]).await?;

    assert_eq!((refused.status(), refused.header("vary")), (StatusCode::OK, Some("Origin")));
    assert_eq!(refused.header("access-control-allow-origin"), None);
    assert_eq!(refused.header("access-control-expose-headers"), None);
    Ok(())
}

/// The answer to a browser that asks whether `https://app.example.com` may send a `PATCH`.
async fn preflight(cors: Cors) -> std::result::Result<Answer, Box<dyn Error>> {
    let headers = [
        ("origin", "https://app.example.com"),
        ("access-control-request-method", "PATCH"),
        ("access-control-request-headers", "content-type"),
    ];

    ask(app().middleware(cors), "OPTIONS", &headers).await
}

#[tokio::test]
async fn answers_a_preflight_request() -> Test {
    let answer = preflight(Cors::origins_with_credentials(["https://app.example.com"])).await?;

    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    assert_eq!(answer.header("access-control-allow-methods"), Some("PATCH"));
    assert_eq!(answer.header("access-control-allow-headers"), Some("content-type"));
    assert_eq!(answer.header("access-control-allow-credentials"), Some("true"));
    assert_eq!(answer.header("access-control-max-age"), Some("600"));
    Ok(())
}

#[tokio::test]
async fn leaves_the_preflight_of_another_origin_to_the_routes() -> Test {
    let answer = preflight(Cors::origins([])).await?;

    assert_eq!(answer.header("allow"), Some("GET, HEAD, OPTIONS"));
    assert_eq!(answer.header("access-control-allow-methods"), None);
    Ok(())
}

#[tokio::test]
async fn opens_a_public_api_to_any_origin() -> Test {
    let answer = ask(app().middleware(Cors::any()), "GET", &[("origin", "https://a.dev")]).await?;

    assert_eq!(answer.header("access-control-allow-origin"), Some("*"));
    assert_eq!(answer.header("vary"), Some("Accept-Version"));
    Ok(())
}

/// The status of a request to this `Host`, in debug on `address`.
async fn in_debug(address: &str, host: &str) -> std::result::Result<StatusCode, Box<dyn Error>> {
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
