//! What runs around the handler of a route.

use std::convert::Infallible;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{self, MethodRouter};
use http::header::IF_MATCH;
use http::{Method, StatusCode};
use tower::{Layer, Service};

use super::kind::Kind;
use super::template::Template;
use super::{Route, refuse_method};
use crate::conditional::tagged_write;
use crate::extract::no_route;
use crate::problem::Problem;
use crate::reply::Result;
use crate::{idempotency, session};

/// What runs around routes: every layer that Axum takes.
///
/// It is a layer of tower, one of [`axum::middleware::from_fn`], [`Throttle`](crate::Throttle) or
/// [`cors`](crate::cors): there is nothing to implement.
pub trait Middleware: Layer<routing::Route, Service: Around> + Clone + Send + Sync + 'static {}

impl<L: Layer<routing::Route, Service: Around> + Clone + Send + Sync + 'static> Middleware for L {}

/// The service that a middleware makes of a route.
pub trait Around:
    Service<Request, Response: IntoResponse + 'static, Error = Infallible, Future: Send + 'static>
    + Clone
    + Send
    + Sync
    + 'static
{
}

impl<T> Around for T where
    T: Service<Request, Response: IntoResponse + 'static, Error = Infallible, Future: Send + 'static>
        + Clone
        + Send
        + Sync
        + 'static
{
}

/// A middleware put around the service of a route.
pub(super) type Wrap = Arc<dyn Fn(MethodRouter) -> MethodRouter + Send + Sync>;

/// What a write does of `If-Match`.
#[derive(Debug, Clone, Copy)]
pub(super) struct VersionCheck {
    /// Tells whether its handler checks it.
    pub(super) is_made: bool,
    /// Tells whether a request must have it.
    pub(super) is_required: bool,
}

/// Refuses an `If-Match` that nobody would check, `412`, and a request without one where the route requires it, `428`
/// (RFC 6585 §3).
async fn check_version(State(check): State<VersionCheck>, request: Request, next: Next) -> Result<Response> {
    let is_sent = request.headers().contains_key(IF_MATCH);

    if is_sent && !check.is_made {
        let detail = "This route does not check If-Match: send the request without it.";
        return Err(Problem::new(StatusCode::PRECONDITION_FAILED, detail));
    }

    if !is_sent && check.is_required {
        let detail = "Send If-Match with the ETag that a GET of the resource gives.";
        return Err(Problem::new(StatusCode::PRECONDITION_REQUIRED, detail));
    }

    Ok(next.run(request).await)
}

pub(super) fn wrap(layer: impl Middleware) -> Wrap {
    Arc::new(move |service: MethodRouter| service.route_layer(layer.clone()))
}

impl Route {
    /// The handler behind what the route declares, then behind its session and its middlewares.
    pub(super) fn service(&self) -> MethodRouter {
        let declared = self.declared(self.service.clone());
        let guarded = if self.is_private { declared.route_layer(from_fn(session::require)) } else { declared };

        self.layers.iter().rev().fold(guarded, |service, layer| layer(service))
    }

    /// The handler, which runs once for each `Idempotency-Key` when the route says so, unless its `If-Match` refuses
    /// the request first.
    fn declared(&self, service: MethodRouter) -> MethodRouter {
        let tagged = if self.write.shows_resource { service.route_layer(from_fn(tagged_write)) } else { service };
        let once = if self.write.is_idempotent { tagged.route_layer(from_fn(idempotency::once)) } else { tagged };

        if *self.method() == Method::GET {
            return once;
        }

        once.route_layer(from_fn_with_state(self.version, check_version))
    }
}

/// All the methods of one path, which answers `404` first when a value of the path is not of its kind.
pub(super) fn checked(path: Template, kinds: Vec<Kind>, service: MethodRouter) -> MethodRouter {
    service.fallback(refuse_method).layer(from_fn_with_state(Arc::new((path, kinds)), check_values))
}

async fn check_values(
    State(declared): State<Arc<(Template, Vec<Kind>)>>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let ((path, kinds), asked) = (&*declared, request.uri().path());
    let accepted = path.values(asked).zip(kinds).all(|(value, kind)| kind.accepts(value));

    if accepted { Ok(next.run(request).await) } else { Err(no_route(asked)) }
}
