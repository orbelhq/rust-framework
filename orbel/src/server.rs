use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use axum::ServiceExt;
use axum::body::Body;
use axum_server::{Handle, Server};
use tokio::net::TcpListener;
use tokio::signal;
use tokio::task::JoinSet;
use tower::ServiceExt as _;

use crate::api::Api;
use crate::cache::Cache;
use crate::config::Config;

/// How long a client may take to send the headers of a request, or to send the next request of its connection.
const HEADERS_TIMEOUT: Duration = Duration::from_secs(10);
/// The read buffer of a connection. A request whose line and headers do not fit answers 431: about 100 KB, because the
/// buffer grows by steps.
const MAX_HEADERS_BYTES: usize = 64 * 1024;
/// How long the requests in flight have to finish once the server stops.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the expired entries of the cache and the expired sessions are removed.
const PRUNE_INTERVAL: Duration = Duration::from_mins(15);

impl Api {
    /// Serves the API on the address of its configuration until an interrupt or, on Unix, a `SIGTERM`. Meanwhile, it
    /// removes the expired files of `CACHE_PATH` and `SESSION_PATH` every 15 minutes.
    ///
    /// # Errors
    ///
    /// When the address cannot be listened on, or the signals cannot be received.
    pub async fn run(self) -> io::Result<()> {
        let listener = TcpListener::bind(self.config().address).await?;
        let stop = stop_signal()?;
        let folders = expiring(self.config()).into_iter();
        let pruning: JoinSet<_> = folders.map(|folder| folder.prune_every(PRUNE_INTERVAL)).collect();
        let served = self.serve(listener, stop).await;
        drop(pruning);

        served
    }

    /// Serves the API on `listener` until `stop` ends, then lets the requests in flight finish, for 10 seconds.
    ///
    /// # Errors
    ///
    /// When the listener has no address.
    pub async fn serve(self, listener: TcpListener, stop: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
        tracing::info!(address = %listener.local_addr()?, "serving");
        let handle = Handle::new();
        // Dropped with this future, the set ends the task that waits for the stop.
        let stopping = JoinSet::from_iter([stop_after(stop, handle.clone())]);
        let service = self.into_service().map_request(|request: http::Request<_>| request.map(Body::new));
        let service = ServiceExt::into_make_service_with_connect_info::<SocketAddr>(service);
        let served = server(listener).handle(handle).serve(service).await;
        drop(stopping);

        served
    }
}

/// What expires in files: the cache, and the sessions unless a store keeps them.
fn expiring(config: &Config) -> Vec<Cache> {
    let mut folders = vec![Cache::new(&config.cache_path)];

    if config.session_store.is_none() {
        folders.push(Cache::new(&config.session_path));
    }

    folders
}

async fn stop_after(stop: impl Future<Output = ()> + Send, handle: Handle<SocketAddr>) {
    stop.await;
    handle.graceful_shutdown(Some(SHUTDOWN_TIMEOUT));
}

/// A server of HTTP/1.1 with the limits that [`axum::serve`] cannot set.
fn server(listener: TcpListener) -> Server<SocketAddr> {
    let mut server = Server::from_listener(listener).http1_only().accept_error_handler(log_refusal);
    server.http_builder().http1().header_read_timeout(HEADERS_TIMEOUT).max_buf_size(MAX_HEADERS_BYTES);

    server
}

/// Logs a connection that the system refused, such as one beyond the open files it allows.
fn log_refusal(_: Option<&SocketAddr>, error: &io::Error) {
    tracing::warn!(%error, "a connection was refused");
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
    use std::io;

    use super::log_refusal;

    #[test]
    fn goes_on_after_a_connection_that_the_system_refused() {
        log_refusal(None, &io::Error::other("too many open files"));
    }
}
