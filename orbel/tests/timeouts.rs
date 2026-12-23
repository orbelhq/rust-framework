//! The time that a client and a handler may take.

use std::error::Error;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use orbel::testing::Client;
use orbel::{App, Config, Resource, Routes, StatusCode, Timeouts, get};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

const SHORT: Duration = Duration::from_millis(200);
const HEAD: &str = "GET /large HTTP/1.1\r\nHost: a\r\n\r\n";
/// More than the buffers of a connection hold.
const LARGE: usize = 24 << 20;

async fn slow() -> Resource<&'static str> {
    sleep(Duration::from_hours(1)).await;
    Resource("done")
}

async fn large() -> Resource<String> {
    Resource("a".repeat(LARGE))
}

fn app(timeouts: Timeouts) -> App {
    let config = Config { timeouts, ..Config::default() };

    App::new(config).routes(|_| Routes::new([get("/slow", slow), get("/large", large)]))
}

async fn start(timeouts: Timeouts) -> Outcome<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(app(timeouts).build()?.serve(listener, std::future::pending()));

    Ok(address)
}

#[tokio::test(start_paused = true)]
async fn stops_a_handler_that_takes_too_long() -> Outcome<()> {
    let late = Client::of(app(Timeouts::default()).build()?).get("/slow").await?;

    assert_eq!(late.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(late.at("/detail")?, "The API took too long to answer.");
    Ok(())
}

/// A client that asks and never reads would keep the answer in memory.
#[tokio::test]
async fn leaves_a_client_that_does_not_read() -> Outcome<()> {
    let address = start(Timeouts { write: SHORT, ..Timeouts::default() }).await?;
    let mut stream = TcpStream::connect(address).await?;
    stream.write_all(HEAD.as_bytes()).await?;
    // The answer has begun: from here, the client is the one that waits.
    stream.read_u8().await?;
    sleep(SHORT * 5).await;
    let read = read_all(&mut stream).await?;

    assert!(read < LARGE, "{read}");
    Ok(())
}

/// What the client gets until the connection ends, well or not.
async fn read_all(stream: &mut TcpStream) -> Outcome<usize> {
    let mut answer = Vec::new();
    let ended = timeout(Duration::from_secs(10), stream.read_to_end(&mut answer)).await?;
    ended
        .map(|_| ())
        .or_else(|error| if error.kind() == io::ErrorKind::ConnectionReset { Ok(()) } else { Err(error) })?;

    Ok(answer.len())
}

#[tokio::test]
async fn leaves_a_client_that_never_ends_its_headers() -> Outcome<()> {
    let address = start(Timeouts { read_header: SHORT, ..Timeouts::default() }).await?;
    let mut stream = TcpStream::connect(address).await?;
    stream.write_all(b"GET /slow HTTP/1.1\r\nHost: a").await?;

    assert_eq!(read_all(&mut stream).await?, 0);
    Ok(())
}
