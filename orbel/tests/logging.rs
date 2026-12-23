//! What the API writes to its log.

use std::error::Error;
use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use orbel::testing::Client;
use orbel::{App, Config, NoContent, Problem, Resource, Result, Routes, State, get};
use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

/// A log kept in memory.
#[derive(Debug, Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Log {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

impl Log {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

async fn show(State(state): State<&'static str>) -> Result<Resource<&'static str>> {
    Ok(Resource(state))
}

async fn fail() -> Result<NoContent> {
    tracing::info!(order = 7, "computing the price");

    Err(Problem::internal(Unread(io::Error::other("disk\nfull"))))
}

/// An error that another one caused.
#[derive(Debug)]
struct Unread(io::Error);

impl fmt::Display for Unread {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("price not read")
    }
}

impl Error for Unread {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

/// The log of `GET path`, sent with the request id `req-1`.
async fn log_of(path: &str) -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    log_with(&[], path).await
}

/// The log of `GET path`, sent with the request id `req-1` in the traces of these parents.
async fn log_with(parents: &[&str], path: &str) -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    log_as(Config::default(), (parents, path)).await
}

/// The log of an API with these settings.
async fn log_as(
    config: Config,
    (parents, path): (&[&str], &str),
) -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    let log = Log::default();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_max_level(Level::TRACE);
    let _guard = tracing::subscriber::set_default(subscriber.with_writer(log.clone()).finish());
    let router = Routes::new([get("/user", show), get("/fail", fail)]).with_state("Ada");
    let client = Client::of(App::new(config).routes(|_| router).build()?);
    let mut request = http::Request::get(path).header("x-request-id", "req-1").body(bytes::Bytes::new())?;

    for parent in parents {
        request.headers_mut().append("traceparent", parent.parse()?);
    }

    client.send(request).await?;

    Ok(log.text())
}

#[tokio::test]
async fn logs_each_request_without_its_query_string() -> Test {
    let log = log_of("/user?token=secret").await?;

    assert!(log.contains(r#"request{id="req-1" method=GET path="/user"}"#), "{log}");
    assert!(log.contains("answered status=200 duration="), "{log}");
    assert!(!log.contains("secret"), "{log}");
    Ok(())
}

#[tokio::test]
async fn writes_the_line_of_a_request_at_its_level() -> Test {
    for level in [Level::ERROR, Level::WARN, Level::INFO, Level::DEBUG, Level::TRACE] {
        let log = log_as(Config { access_log_level: level, ..Config::default() }, (&[], "/user")).await?;

        assert!(log.contains(&format!("{level} request{{id=\"req-1\"")), "{log}");
    }

    assert_eq!(Config::default().access_log_level, Level::DEBUG);
    Ok(())
}

#[tokio::test]
async fn logs_the_cause_of_an_internal_error() -> Test {
    let log = log_of("/fail").await?;

    assert!(log.contains("ERROR request{id=\"req-1\""), "{log}");
    assert!(log.contains(r#"Internal Server Error status=500 cause="price not read: disk\nfull""#), "{log}");
    Ok(())
}

#[tokio::test]
async fn logs_the_lines_of_a_handler_with_its_request() -> Test {
    let log = log_of("/fail").await?;

    assert!(
        log.contains(r#"INFO request{id="req-1" method=GET path="/fail"}: logging: computing the price order=7"#),
        "{log}"
    );
    assert_eq!(log.lines().count(), 3, "{log}");
    Ok(())
}

const PARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

#[tokio::test]
async fn logs_the_trace_that_a_request_belongs_to() -> Test {
    let next = PARENT.replacen("00", "01", 1) + "-more";

    for parent in [PARENT, &next] {
        let log = log_with(&[parent], "/user").await?;
        assert!(log.contains(r#"trace_id="4bf92f3577b34da6a3ce929d0e0e4736""#), "{log}");
    }

    Ok(())
}

#[tokio::test]
async fn leaves_out_a_trace_that_is_not_valid() -> Test {
    let wrong = [
        PARENT.replacen("00", "ff", 1),
        format!("{PARENT}-more"),
        PARENT.to_uppercase(),
        PARENT.replace("4bf92f3577b34da6a3ce929d0e0e4736", &"0".repeat(32)),
        PARENT.replace("00f067aa0ba902b7", &"0".repeat(16)),
        PARENT.replace("4bf9", "4bf"),
        String::from("00-1"),
    ];

    for parent in &wrong {
        assert!(!log_with(&[parent], "/user").await?.contains("trace_id"), "{parent}");
    }

    assert!(!log_with(&[PARENT, PARENT], "/user").await?.contains("trace_id"));
    Ok(())
}

#[tokio::test]
async fn logs_the_stop_of_the_server() -> Test {
    let log = Log::default();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(log.clone());
    let _guard = tracing::subscriber::set_default(subscriber.finish());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    App::new(Config::default()).build()?.serve(listener, async {}).await?;

    assert!(log.text().contains("shutting down"), "{}", log.text());
    Ok(())
}
