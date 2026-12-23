//! What the API writes to its log.

use std::error::Error;
use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use orbel::testing::Client;
use orbel::{App, Config, NoContent, Problem, Resource, Result, Routes, State, get};
use tracing_subscriber::fmt::MakeWriter;

type Test = std::result::Result<(), Box<dyn Error>>;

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
async fn log_of(path: &str) -> std::result::Result<String, Box<dyn Error>> {
    let log = Log::default();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_max_level(tracing::Level::DEBUG);
    let _guard = tracing::subscriber::set_default(subscriber.with_writer(log.clone()).finish());
    let router = Routes::new([get("/user", show), get("/fail", fail)]).with_state("Ada");
    let client = Client::of(App::new(Config::default()).routes(|_| router).build()?);
    client.with_header("x-request-id".parse()?, "req-1".parse()?).get(path).await?;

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
