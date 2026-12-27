use std::future::{Ready, ready};
use std::io::{self, IsTerminal, stdout};
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::Duration;

use axum::ServiceExt;
use axum::body::Body;
use axum_server::accept::Accept;
use axum_server::{Handle, Server};
use tokio::net::{TcpListener, TcpStream};
use tokio::signal;
use tokio::task::JoinSet;
use tokio::time::sleep;
use tokio_io_timeout::TimeoutStream;
use tower::ServiceExt as _;
use tracing::Level;

use crate::api::Api;
use crate::config::Timeouts;

/// The read buffer of a connection. A request whose line and headers do not fit answers 431: about 100 KB, because the
/// buffer grows by steps.
const MAX_HEADERS_BYTES: usize = 64 * 1024;
/// How often the expired entries of the cache, the sessions among them, and the expired answers are removed.
const PRUNE_INTERVAL: Duration = Duration::from_hours(1);

impl Api {
    /// Serves the API on the address of its configuration until an interrupt or, on Unix, a `SIGTERM`. Meanwhile, it
    /// [prunes](Self::prune) what has expired every hour.
    ///
    /// # Errors
    ///
    /// When the address cannot be listened on, or the signals cannot be received.
    pub async fn run(self) -> io::Result<()> {
        let listener = TcpListener::bind(self.config().address).await?;
        let stop = stop_signal()?;
        let pruning = JoinSet::from_iter([self.clone().prune_every(PRUNE_INTERVAL)]);
        let served = self.serve(listener, stop).await;
        drop(pruning);

        served
    }

    /// Prunes the API now, then after each `pause`, without end. When it cannot, it warns, and the API goes on.
    async fn prune_every(self, pause: Duration) {
        loop {
            self.prune().await.unwrap_or_else(|error| tracing::warn!(%error, "what has expired could not be removed"));
            sleep(pause).await;
        }
    }

    /// Serves the API on `listener` until `stop` ends, then lets the requests in flight finish, for `SHUTDOWN_TIMEOUT`.
    ///
    /// # Errors
    ///
    /// When the listener has no address.
    pub async fn serve(self, listener: TcpListener, stop: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
        tracing::info!(address = %listener.local_addr()?, "serving");
        let (handle, timeouts) = (Handle::new(), self.config().timeouts);
        // Dropped with this future, the set ends the task that waits for the stop.
        let stopping = JoinSet::from_iter([stop_after(stop, handle.clone(), timeouts.shutdown)]);
        let service = self.into_service().map_request(|request: http::Request<_>| request.map(Body::new));
        let service = ServiceExt::into_make_service_with_connect_info::<SocketAddr>(service);
        let served = server(listener, timeouts).handle(handle).serve(service).await;
        drop(stopping);

        served
    }
}

async fn stop_after(stop: impl Future<Output = ()> + Send, handle: Handle<SocketAddr>, limit: Duration) {
    stop.await;
    tracing::info!("shutting down");
    handle.graceful_shutdown(Some(limit));
}

/// A server of HTTP/1.1 with the limits that [`axum::serve`] cannot set.
fn server(listener: TcpListener, timeouts: Timeouts) -> Server<SocketAddr, Written> {
    let mut server = Server::from_listener(listener).http1_only().accept_error_handler(log_refusal);
    server.http_builder().http1().header_read_timeout(timeouts.read_header).max_buf_size(MAX_HEADERS_BYTES);

    server.acceptor(Written { within: timeouts.write })
}

/// Cuts the connection of a client that takes no byte of its answer for this time.
#[derive(Debug, Clone, Copy)]
struct Written {
    within: Duration,
}

impl<S> Accept<TcpStream, S> for Written {
    type Stream = Pin<Box<TimeoutStream<TcpStream>>>;
    type Service = S;
    type Future = Ready<io::Result<(Self::Stream, S)>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let mut stream = TimeoutStream::new(stream);
        stream.set_write_timeout(Some(self.within));

        ready(Ok((Box::pin(stream), service)))
    }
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

/// Writes the log for a person on a terminal, and without colours to a file or a collector. A line that cannot be
/// written is lost: `tracing` would say it on the error output, and panic when the same collector, gone, read both.
pub(crate) fn log(level: Level) {
    let lines = tracing_subscriber::fmt().with_max_level(level).with_ansi(stdout().is_terminal());
    let subscriber = lines.log_internal_errors(false);

    // The project may have set its own.
    subscriber.try_init().unwrap_or_default();
}

#[cfg(test)]
mod tests {
    use std::io;

    use tracing::{Level, dispatcher};

    use super::{log, log_refusal};

    #[test]
    fn gives_the_log_a_writer() {
        log(Level::ERROR);

        assert!(dispatcher::has_been_set());
    }

    #[test]
    fn goes_on_after_a_connection_that_the_system_refused() {
        log_refusal(None, &io::Error::other("too many open files"));
    }
}
