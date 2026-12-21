mod cors;
mod local;
mod throttle;

use std::fmt;
use std::sync::Arc;

use crate::handler::BoxFuture;
use crate::reply::{Response, Result};
use crate::request::Request;

pub use cors::Cors;
pub(crate) use local::LocalOnly;
pub use throttle::Throttle;

/// A step around the handlers: it passes the request on with `next.run(request)`, or answers it itself.
///
/// ```
/// use orbel::{Middleware, Next, Problem, Request, Response, Result, StatusCode};
///
/// struct RequireKey(&'static str);
///
/// impl Middleware for RequireKey {
///     async fn handle(&self, request: Request, next: Next<'_>) -> Result<Response> {
///         if request.header("x-api-key") != Some(self.0) {
///             return Err(Problem::new(StatusCode::UNAUTHORIZED, "Send a valid X-Api-Key."));
///         }
///
///         Ok(next.run(request).await)
///     }
/// }
/// ```
pub trait Middleware: Send + Sync + 'static {
    /// Answers the request. A problem is answered as problem details, as that of a handler is.
    fn handle(&self, request: Request, next: Next<'_>) -> impl Future<Output = Result<Response>> + Send;
}

/// A middleware of any type, as a list of them holds it.
pub(crate) type SharedMiddleware = Arc<dyn AnyMiddleware>;

/// [`Middleware`] with its future on the heap, so that a list can hold middlewares of different types.
pub(crate) trait AnyMiddleware: Send + Sync {
    fn handle_boxed<'a>(&'a self, request: Request, next: Next<'a>) -> BoxFuture<'a, Result<Response>>;
}

impl<M: Middleware> AnyMiddleware for M {
    fn handle_boxed<'a>(&'a self, request: Request, next: Next<'a>) -> BoxFuture<'a, Result<Response>> {
        Box::pin(self.handle(request, next))
    }
}

/// What the middlewares lead to: the router of the API, or the handler of a route.
pub(crate) trait Endpoint: Send + Sync {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Response>>;
}

/// The rest of the way of a request: the middlewares left, then the handler.
#[derive(Clone, Copy)]
pub struct Next<'a> {
    layers: &'a [SharedMiddleware],
    endpoint: &'a dyn Endpoint,
    debug: bool,
}

impl<'a> Next<'a> {
    /// The way through `layers`, the first one outermost, to `endpoint`.
    pub(crate) fn new(layers: &'a [SharedMiddleware], endpoint: &'a dyn Endpoint) -> Self {
        Self { layers, endpoint, debug: false }
    }

    /// Shows the cause of internal errors to the client.
    pub(crate) const fn with_debug(mut self, debug: bool) -> Self {
        self.debug = debug;
        self
    }

    /// Answers the request. An error is already problem details here, so that a middleware can add its headers to
    /// every answer.
    pub async fn run(self, request: Request) -> Response {
        let answer = match self.layers.split_first() {
            Some((layer, layers)) => layer.handle_boxed(request, Self { layers, ..self }).await,
            None => self.endpoint.answer(request).await,
        };

        answer.unwrap_or_else(|problem| problem.into_response(self.debug))
    }
}

impl fmt::Debug for Next<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Next").field("layers", &self.layers.len()).finish_non_exhaustive()
    }
}
