//! The sessions of signed-in clients, as the routes of an API start, read, rotate and end them.

use std::error::Error;
use std::path::Path;
use std::{fs, io};

use orbel::header::{HeaderName, SET_COOKIE};
use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, NoContent, Resource, Result, RouteError, Routes, Session, Sessions, State, StatusCode, delete, get,
    post, put,
};
use serde_json::{Value, json};
use tempfile::TempDir;

/// The challenge that every Orbel framework answers to a wrong token (RFC 6750).
const CHALLENGE: &str = "Bearer error=\"invalid_token\", error_description=\"The token is invalid or expired.\"";
const FORGED: &str = "The X-CSRF-Token header is missing or does not match the session.";

type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
type Test = Outcome<()>;

/// An answer that sets the session cookie.
type WithCookie<T> = ([(HeaderName, String); 1], T);

/// What the client needs to use the session.
fn credentials(sessions: &Sessions, session: &Session<String>) -> WithCookie<Resource<Value>> {
    let shown = json!({ "token": session.token(), "csrf": session.csrf_token() });

    ([(SET_COOKIE, sessions.cookie(session))], Resource(shown))
}

async fn sign_in(State(sessions): State<Sessions>) -> Result<WithCookie<Resource<Value>>> {
    let session = sessions.start("1", String::from("Ada")).await?;

    Ok(credentials(&sessions, &session))
}

async fn me(session: Session<String>) -> Result<Resource<String>> {
    Ok(Resource(session.values))
}

/// Reads values that the session does not hold.
async fn count(session: Session<u64>) -> Result<Resource<u64>> {
    Ok(Resource(session.values))
}

async fn rotate(State(sessions): State<Sessions>, session: Session<String>) -> Result<WithCookie<Resource<Value>>> {
    let rotated = sessions.rotate(session).await?;

    Ok(credentials(&sessions, &rotated))
}

async fn sign_out(State(sessions): State<Sessions>, session: Session<String>) -> Result<WithCookie<NoContent>> {
    sessions.end(&session).await?;

    Ok(([(SET_COOKIE, sessions.expired_cookie())], NoContent))
}

/// The client of an API that keeps its sessions at `cache_path`.
fn client(cache_path: &Path, session_cookie: bool) -> std::result::Result<Client, RouteError> {
    let config = Config { cache_path: cache_path.into(), session_cookie, ..Config::default() };
    let routes = |app: &App| {
        Routes::new([
            post("/sessions", sign_in),
            get("/me", me).summary("Who am I").mcp().require_session(),
            get("/count", count).require_session(),
            get("/open", me).summary("A route that forgot the session").mcp(),
        ])
        .group("/sessions", Routes::new([put("", rotate), delete("", sign_out)]).require_session())
        .with_state(app.sessions())
    };

    App::new(config).routes(routes).build().map(Client::of)
}

/// The sessions in the files of the folder.
fn sessions(folder: &Path) -> Sessions {
    App::new(Config { cache_path: folder.into(), ..Config::default() }).sessions()
}

/// An API in a folder of its own, and the answer to a client that signs in.
async fn signed_in(session_cookie: bool) -> Outcome<(TempDir, Client, Answer)> {
    let folder = tempfile::tempdir()?;
    let client = client(folder.path(), session_cookie)?;
    let started = client.post("/sessions", &json!({})).await?;

    Ok((folder, client, started))
}

fn text(answer: &Answer, pointer: &str) -> Outcome<String> {
    Ok(answer.at(pointer)?.as_str().ok_or("no text")?.to_owned())
}

/// The client, which sends this `Authorization`.
fn with_authorization(client: &Client, value: &str) -> Outcome<Client> {
    Ok(client.clone().with_header("authorization".parse()?, value.parse()?))
}

fn with_token(client: &Client, answer: &Answer) -> Outcome<Client> {
    with_authorization(client, &format!("Bearer {}", text(answer, "/data/token")?))
}

/// The client, which sends the cookie of the answer among others.
fn with_cookie(client: &Client, answer: &Answer) -> Outcome<Client> {
    let cookies = format!("theme=dark; flag; __Host-orbel_session={}", text(answer, "/data/token")?);

    Ok(client.clone().with_header("cookie".parse()?, cookies.parse()?))
}

#[tokio::test]
async fn opens_a_route_to_a_signed_in_client() -> Test {
    let (_folder, client, started) = signed_in(false).await?;

    assert_eq!(text(&started, "/data/token")?.len(), 64);
    assert_eq!(with_token(&client, &started)?.get("/me").await?.at("/data")?, "Ada");
    Ok(())
}

#[tokio::test]
async fn refuses_the_token_of_a_session_that_ended() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let signed = with_token(&client, &started)?;
    assert_eq!(signed.delete("/sessions").await?.status(), StatusCode::NO_CONTENT);

    let refused = signed.get("/me").await?;
    assert_eq!((refused.status(), refused.header("www-authenticate")), (StatusCode::UNAUTHORIZED, Some(CHALLENGE)));
    assert_eq!(refused.at("/detail")?, "The token is invalid or expired.");
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    Ok(())
}

#[tokio::test]
async fn accepts_the_token_whatever_the_case_of_its_scheme() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let signed = with_authorization(&client, &format!("bearer  {}", text(&started, "/data/token")?))?;

    assert_eq!(signed.get("/me").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn asks_for_a_token() -> Test {
    let (_folder, client, _) = signed_in(false).await?;

    for header in ["Bearer", "Bearer ", "Bearer a b", "Basic YTpi", ""] {
        let refused = with_authorization(&client, header)?.get("/me").await?;

        assert_eq!((refused.status(), refused.header("www-authenticate")), (StatusCode::UNAUTHORIZED, Some("Bearer")));
        assert_eq!(refused.at("/detail")?, "A bearer token is required.");
    }

    Ok(())
}

#[tokio::test]
async fn rotates_a_session() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let old = with_token(&client, &started)?;
    let rotated = old.put("/sessions", &json!({})).await?;

    assert_ne!(text(&rotated, "/data/token")?, text(&started, "/data/token")?);
    assert_eq!(old.get("/me").await?.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(with_token(&client, &rotated)?.get("/me").await?.at("/data")?, "Ada");
    Ok(())
}

#[tokio::test]
async fn gives_a_cookie_that_only_this_host_reads() -> Test {
    let (_folder, client, started) = signed_in(true).await?;
    let token = text(&started, "/data/token")?;
    let given = format!("__Host-orbel_session={token}; Path=/; Max-Age=7200; HttpOnly; Secure; SameSite=Lax");
    let removed = with_token(&client, &started)?.delete("/sessions").await?;

    assert_eq!(started.header("set-cookie"), Some(given.as_str()));
    assert_eq!(started.header("cache-control"), Some("no-store"));
    assert_eq!(
        removed.header("set-cookie"),
        Some("__Host-orbel_session=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax")
    );
    Ok(())
}

/// The browser, which sends this CSRF token.
fn with_csrf(browser: &Client, token: &str) -> Outcome<Client> {
    Ok(browser.clone().with_header("x-csrf-token".parse()?, token.parse()?))
}

#[tokio::test]
async fn reads_the_session_of_a_cookie() -> Test {
    let (_folder, client, started) = signed_in(true).await?;
    let browser = with_cookie(&client, &started)?;
    let proven = with_csrf(&browser, &text(&started, "/data/csrf")?)?;

    assert_eq!(browser.get("/me").await?.at("/data")?, "Ada");
    assert_eq!(proven.delete("/sessions").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn refuses_a_cookie_that_changes_something_without_its_csrf_token() -> Test {
    let (_folder, client, started) = signed_in(true).await?;
    let browser = with_cookie(&client, &started)?;

    for forged in [browser.clone(), with_csrf(&browser, "wrong")?] {
        let refused = forged.delete("/sessions").await?;

        assert_eq!((refused.status(), refused.at("/detail")?), (StatusCode::FORBIDDEN, json!(FORGED)));
    }

    Ok(())
}

#[tokio::test]
async fn ignores_the_cookie_unless_it_is_on() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let refused = with_cookie(&client, &started)?.get("/me").await?;

    assert_eq!(refused.at("/detail")?, "A bearer token is required.");
    Ok(())
}

#[tokio::test]
async fn answers_401_when_the_values_changed_of_type_and_500_when_the_route_forgot_the_session() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let signed = with_token(&client, &started)?;

    assert_eq!(signed.get("/count").await?.header("www-authenticate"), Some(CHALLENGE));
    assert_eq!(signed.get("/open").await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

/// The names of the tools that the client sees.
async fn tools(client: &Client) -> Outcome<Vec<Value>> {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let listed = client.post("/mcp", &message).await?.at("/result/tools")?;

    Ok(listed.as_array().into_iter().flatten().filter_map(|tool| tool.get("name").cloned()).collect())
}

/// The answer to an agent that calls the tool of `GET /me`.
async fn call_me(client: &Client) -> Outcome<Answer> {
    let params = json!({ "name": "get_me", "arguments": {} });

    client.post("/mcp", &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })).await
}

#[tokio::test]
async fn shows_a_private_tool_to_a_signed_in_agent_only() -> Test {
    let (_folder, client, started) = signed_in(false).await?;
    let signed = with_token(&client, &started)?;

    assert_eq!(tools(&client).await?, ["get_open"]);
    assert_eq!(tools(&with_authorization(&client, "Bearer unknown")?).await?, ["get_open"]);
    assert_eq!(tools(&signed).await?, ["get_me", "get_open"]);
    assert_eq!(call_me(&client).await?.at("/error/message")?, "Unknown tool: get_me");
    assert_eq!(call_me(&signed).await?.at("/result/structuredContent/data")?, "Ada");
    Ok(())
}

#[tokio::test]
async fn answers_500_when_the_sessions_cannot_be_kept() -> Test {
    let file = tempfile::NamedTempFile::new()?;
    let client = client(file.path(), false)?;
    let signed = with_authorization(&client, "Bearer token")?;

    assert_eq!(client.post("/sessions", &json!({})).await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(signed.get("/me").await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(call_me(&signed).await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

/// Puts a folder in place of the only file of the sessions, so that it cannot be removed.
fn lock(folder: &Path) -> io::Result<()> {
    let entry = folder.read_dir()?.next().ok_or(io::ErrorKind::NotFound)??.path();

    fs::remove_file(&entry).and_then(|()| fs::create_dir(entry))
}

#[tokio::test]
async fn leaves_no_new_session_behind_when_the_old_one_cannot_end() -> Test {
    let folder = tempfile::tempdir()?;
    let sessions = sessions(folder.path());
    let session = sessions.start("1", String::from("Ada")).await?;
    lock(folder.path())?;

    assert!(sessions.rotate(session).await.is_err());
    assert_eq!(folder.path().read_dir()?.count(), 1);
    Ok(())
}

#[tokio::test]
async fn hides_the_token_in_a_log() -> Test {
    let folder = tempfile::tempdir()?;
    let sessions = sessions(folder.path());
    let session = sessions.start("1", 7).await?;

    assert_eq!(format!("{session:?}"), "Session { values: 7, .. }");
    Ok(())
}
