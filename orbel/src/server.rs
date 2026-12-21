use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::{Pin, pin};
use std::time::Duration;

use bytes::Bytes;
use futures_util::TryFutureExt;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::Service;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::{TcpListener, TcpStream};
use tokio::signal;
use tokio::time::{sleep, timeout};

use crate::api::Api;
use crate::cache::Cache;
use crate::handler::BoxFuture;

/// How long a client may take to send the headers of a request, or to send the next request of its connection.
const HEADERS_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest line and headers of a request, refused with 431 beyond.
const MAX_HEADERS_BYTES: usize = 64 * 1024;
/// How long the requests in flight have to finish once the server stops.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the expired entries of the cache are removed.
const PRUNE_INTERVAL: Duration = Duration::from_mins(15);
/// The pause after a connection that the system refused, such as one beyond the open files it allows.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

impl Api {
    /// Serves the API on the address of its configuration until an interrupt or, on Unix, a `SIGTERM`. Meanwhile, it
    /// removes the expired entries of the cache every 15 minutes.
    ///
    /// # Errors
    ///
    /// When the address cannot be listened on, or the signals cannot be received.
    pub async fn run(self) -> io::Result<()> {
        let listener = TcpListener::bind(self.config().address).await?;
        let stop = stop_signal()?;
        let pruning = tokio::spawn(Cache::new(&self.config().cache_path).prune_every(PRUNE_INTERVAL));
        let served = self.serve(listener, stop).await;
        pruning.abort();

        served
    }

    /// Serves the API on `listener` until `stop` ends, then lets the requests in flight finish, for 10 seconds.
    ///
    /// # Errors
    ///
    /// When the listener has no address.
    pub async fn serve(self, listener: TcpListener, stop: impl Future<Output = ()> + Send) -> io::Result<()> {
        let connections = GracefulShutdown::new();
        tracing::info!(address = %listener.local_addr()?, "serving");

        let mut stop = pin!(stop);

        while let Some(accepted) = accept(&listener, stop.as_mut()).await {
            open(&self, accepted, &connections).await;
        }

        drop(listener);

        finish(connections).await;
        Ok(())
    }
}

/// Waits for the requests in flight, for 10 seconds at most.
async fn finish(connections: GracefulShutdown) {
    if timeout(SHUTDOWN_TIMEOUT, connections.shutdown()).await.is_err() {
        tracing::warn!("stopped before every request finished");
    }
}

/// A connection, or what the system says of its failure, once a client opens one.
type Accepted = io::Result<(TcpStream, SocketAddr)>;

/// The next connection, `None` once `stop` ends.
async fn accept(listener: &TcpListener, stop: Pin<&mut (impl Future<Output = ()> + Send)>) -> Option<Accepted> {
    tokio::select! {
        accepted = listener.accept() => Some(accepted),
        () = stop => None,
    }
}

/// Serves a connection in its own task.
async fn open(api: &Api, accepted: Accepted, connections: &GracefulShutdown) {
    match accepted {
        Ok((stream, peer)) => serve_connection(Connection { api: api.clone(), peer: peer.ip() }, stream, connections),
        Err(error) => {
            tracing::warn!(%error, "a connection was refused");
            sleep(ACCEPT_PAUSE).await;
        }
    }
}

fn serve_connection(service: Connection, stream: TcpStream, connections: &GracefulShutdown) {
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADERS_TIMEOUT)
        .max_header_size(MAX_HEADERS_BYTES)
        .serve_connection(TokioIo::new(stream), service);

    tokio::spawn(connections.watch(connection).unwrap_or_else(|error| tracing::debug!(%error, "connection closed")));
}

/// One client and the API that answers it.
#[derive(Debug)]
struct Connection {
    api: Api,
    peer: IpAddr,
}

impl Service<http::Request<Incoming>> for Connection {
    type Response = http::Response<Full<Bytes>>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Infallible>>;

    fn call(&self, request: http::Request<Incoming>) -> Self::Future {
        let (api, peer) = (self.api.clone(), self.peer);

        Box::pin(async move { Ok(api.handle(request, peer).await.map(Full::new)) })
    }
}

/// Ends at the first interrupt or `SIGTERM`.
#[cfg(unix)]
fn stop_signal() -> io::Result<impl Future<Output = ()> + Send> {
    let mut interrupt = signal::unix::signal(signal::unix::SignalKind::interrupt())?;
    let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())?;

    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// Ends at the first interrupt.
#[cfg(windows)]
fn stop_signal() -> io::Result<impl Future<Output = ()> + Send> {
    let mut interrupt = signal::windows::ctrl_c()?;

    Ok(async move { drop(interrupt.recv().await) })
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io;

    use hyper_util::server::graceful::GracefulShutdown;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::Instant;

    use super::{ACCEPT_PAUSE, open};
    use crate::{App, Config};

    #[tokio::test(start_paused = true)]
    async fn pauses_after_a_connection_that_the_system_refused() -> Result<(), Box<dyn Error>> {
        let (api, connections) = (App::new(Config::default()).build()?, GracefulShutdown::new());
        let start = Instant::now();
        open(&api, Err(io::Error::other("too many open files")), &connections).await;

        assert!(start.elapsed() >= ACCEPT_PAUSE);
        Ok(())
    }

    #[tokio::test]
    async fn follows_a_connection_until_it_closes() -> Result<(), Box<dyn Error>> {
        let (api, connections) = (App::new(Config::default()).build()?, GracefulShutdown::new());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = TcpStream::connect(listener.local_addr()?).await?;
        open(&api, listener.accept().await, &connections).await;

        assert_eq!(connections.count(), 1);
        drop(client);
        connections.shutdown().await;
        Ok(())
    }
}
