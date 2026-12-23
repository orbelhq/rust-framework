//! The API behind a real connection: serving, stopping and the clients that never finish.

use std::error::Error;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{self, Command};
use std::time::Duration;

use orbel::{App, Config, Json, NoContent, Resource, Result, Routes, State, get, post};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

/// The bytes that the headers of a request may take.
const HEADERS_LIMIT: usize = 64 * 1024;

#[derive(Debug, Deserialize, JsonSchema)]
struct Nothing {}

async fn slow(State(pause): State<Duration>) -> Result<Resource<&'static str>> {
    sleep(pause).await;
    Ok(Resource("done"))
}

async fn read(Json(Nothing {}): Json<Nothing>) -> Result<NoContent> {
    Ok(NoContent)
}

fn in_memory() -> std::result::Result<Config, Box<dyn Error + Send + Sync>> {
    Ok(Config { database_url: "sqlite::memory:".parse()?, ..Config::default() })
}

fn app(config: Config, pause: Duration) -> App {
    App::new(config).routes(|_| Routes::new([get("/slow", slow), post("/read", read)]).with_state(pause))
}

/// A server, the sender that stops it, and its address.
struct Server {
    address: SocketAddr,
    stop: oneshot::Sender<()>,
    served: JoinHandle<io::Result<()>>,
}

async fn start(pause: Duration) -> std::result::Result<Server, Box<dyn Error + Send + Sync>> {
    serving(Config::default(), pause).await
}

async fn serving(config: Config, pause: Duration) -> std::result::Result<Server, Box<dyn Error + Send + Sync>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let (stop, stopped) = oneshot::channel();
    let api = app(config, pause).build()?;
    let served = tokio::spawn(api.serve(listener, async { stopped.await.unwrap_or_default() }));

    Ok(Server { address, stop, served })
}

/// Sends `request` as it is, and reads until the server closes the connection.
async fn exchange(address: SocketAddr, request: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect(address).await?;
    let mut answer = String::new();
    stream.write_all(request.as_bytes()).await?;
    stream.read_to_string(&mut answer).await?;

    Ok(answer)
}

#[tokio::test]
async fn serves_until_it_is_stopped() -> Test {
    let server = start(Duration::ZERO).await?;
    let answer = exchange(server.address, "GET /health HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await?;
    server.stop.send(()).map_err(|()| "stopped already")?;
    server.served.await??;

    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n") && answer.ends_with(r#"{"data":{"status":"ok"}}"#), "{answer}");
    assert!(TcpStream::connect(server.address).await.is_err());
    Ok(())
}

/// The status line of the answer to a target, sent with this `Host`.
async fn asked(address: SocketAddr, (target, host): (&str, &str)) -> io::Result<String> {
    let request = format!("{target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    let answer = exchange(address, &request).await?;

    Ok(answer.lines().next().unwrap_or_default().to_owned())
}

/// The two targets of RFC 9112 (3.2) that are no path: the server itself, and a whole URL, whose host counts.
#[tokio::test]
async fn answers_a_target_that_is_no_path() -> Test {
    let config = Config { hosts: vec!["api.example.com".parse()?], ..Config::default() };
    let server = serving(config, Duration::ZERO).await?;

    for (target, host, status) in [
        ("OPTIONS *", "evil.example", "204 No Content"),
        ("GET http://api.example.com/slow", "evil.example", "200 OK"),
        ("GET http://evil.example/slow", "api.example.com", "421 Misdirected Request"),
    ] {
        assert_eq!(asked(server.address, (target, host)).await?, format!("HTTP/1.1 {status}"), "{target}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_http() -> Test {
    let answer = exchange(start(Duration::ZERO).await?.address, "garbage\r\n\r\n").await?;

    assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
    Ok(())
}

#[tokio::test]
async fn refuses_headers_without_end() -> Test {
    let server = start(Duration::ZERO).await?;
    // Exactly the limit: the server reads all of it, so its close cannot reset the connection before the answer.
    let request = format!("GET /health HTTP/1.1\r\nX-Long: {}", "a".repeat(HEADERS_LIMIT - 30));
    assert_eq!(request.len(), HEADERS_LIMIT);
    let answer = exchange(server.address, &request).await?;

    assert!(answer.starts_with("HTTP/1.1 431"), "{answer}");
    Ok(())
}

#[tokio::test]
async fn finishes_the_requests_in_flight() -> Test {
    let server = start(Duration::from_millis(200)).await?;
    let request = "GET /slow HTTP/1.1\r\nHost: a\r\n\r\n";
    let answer = tokio::spawn(exchange(server.address, request));
    sleep(Duration::from_millis(100)).await;
    server.stop.send(()).map_err(|()| "stopped already")?;
    server.served.await??;

    assert!(answer.await??.ends_with(r#"{"data":"done"}"#));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stops_without_a_request_that_never_ends() -> Test {
    let server = start(Duration::from_hours(1)).await?;
    let mut stream = TcpStream::connect(server.address).await?;
    stream.write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n").await?;
    sleep(Duration::from_millis(50)).await;
    server.stop.send(()).map_err(|()| "stopped already")?;

    Ok(server.served.await??)
}

#[tokio::test(start_paused = true)]
async fn refuses_a_body_that_never_arrives() -> Test {
    let server = start(Duration::ZERO).await?;
    let headers = "POST /read HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n";
    let answer = exchange(server.address, headers).await?;

    assert!(answer.starts_with("HTTP/1.1 408 "), "{answer}");
    Ok(())
}

#[tokio::test]
async fn refuses_a_body_cut_short() -> Test {
    let server = start(Duration::ZERO).await?;
    let mut stream = TcpStream::connect(server.address).await?;
    let mut answer = String::new();
    stream
        .write_all(b"POST /read HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\nContent-Length: 9\r\n\r\n{")
        .await?;
    stream.shutdown().await?;
    stream.read_to_string(&mut answer).await?;

    assert!(answer.is_empty() || answer.starts_with("HTTP/1.1 400 "), "{answer}");
    Ok(())
}

/// The settings of an API that has an expired session in the folder.
async fn with_expired_session(folder: &Path) -> std::result::Result<Config, Box<dyn Error + Send + Sync>> {
    let (address, session_lifetime) = ("127.0.0.1:0".parse()?, Duration::ZERO);
    let config = Config { address, cache_path: folder.into(), session_lifetime, ..in_memory()? };
    App::new(config.clone()).sessions().start("1", "expired").await?;

    Ok(config)
}

/// Runs the API in this process, then sends the signal to it. Meanwhile, the API removes the expired session.
async fn run_until(signal: &str) -> Test {
    let folder = tempfile::tempdir()?;
    let config = with_expired_session(folder.path()).await?;
    let served = tokio::spawn(app(config, Duration::ZERO).run());
    sleep(Duration::from_millis(200)).await;
    let sent = Command::new("kill").args([signal, &process::id().to_string()]).status()?;

    assert_eq!((sent.success(), folder.path().read_dir()?.count()), (true, 0));
    served.await?
}

#[tokio::test]
async fn runs_until_an_interrupt_or_a_sigterm() -> Test {
    run_until("-INT").await?;
    run_until("-TERM").await
}

#[tokio::test]
async fn ends_its_tasks_when_it_is_given_up() -> Test {
    let mut server = start(Duration::ZERO).await?;
    exchange(server.address, "GET /slow HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await?;
    server.served.abort();

    Ok(timeout(Duration::from_secs(5), server.stop.closed()).await?)
}

#[tokio::test]
async fn fails_on_an_address_already_in_use() -> Test {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let config = Config { address: listener.local_addr()?, ..in_memory()? };
    let error = app(config, Duration::ZERO).run().await.err();

    assert_eq!(error.and_then(|error| Some(error.downcast_ref::<io::Error>()?.kind())), Some(io::ErrorKind::AddrInUse));
    Ok(())
}
