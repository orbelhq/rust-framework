//! What runs around the handler of a route.

use std::convert::Infallible;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn, from_fn_with_state, map_request};
use axum::response::{IntoResponse, Response};
use axum::routing::{self, MethodRouter};
use http::header::{IF_MATCH, IF_NONE_MATCH};
use http::{Method, StatusCode};
use tower::{Layer, Service};

use super::Route;
use super::kind::Kind;
use super::template::Template;
use crate::conditional::{compared, tagged_write};
use crate::extract::{bounded, no_route};
use crate::outgoing::kept;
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

/// What a write does of `If-Match` and `If-None-Match`.
#[derive(Debug, Clone, Copy)]
pub(super) struct VersionCheck {
    /// Tells whether its handler checks them.
    pub(super) is_made: bool,
    /// Tells whether a request must have `If-Match`.
    pub(super) is_required: bool,
}

/// Refuses a condition that nobody would check, `412`, such as the `If-None-Match: *` of a `PUT` that must not write
/// over a resource, and a request without `If-Match` where the route requires it, `428` (RFC 6585 §3).
async fn check_version(State(check): State<VersionCheck>, request: Request, next: Next) -> Result<Response> {
    let is_sent = request.headers().contains_key(IF_MATCH);

    if !check.is_made && [IF_MATCH, IF_NONE_MATCH].iter().any(|name| request.headers().contains_key(name)) {
        let detail = "This route checks neither If-Match nor If-None-Match: send the request without them.";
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
        let declared = match self.contract.max_age {
            Some(max_age) => declared.route_layer(from_fn_with_state(max_age, kept)),
            None => declared,
        };
        let guarded = if self.contract.is_private { declared.route_layer(from_fn(session::require)) } else { declared };

        self.contract.layers.iter().rev().fold(guarded, |service, layer| layer(service))
    }

    /// The handler, which runs once for each `Idempotency-Key` when the route says so, unless its `If-Match` refuses
    /// the request first.
    fn declared(&self, service: MethodRouter) -> MethodRouter {
        let bounded = service.route_layer(map_request(bounded));
        let compared = if self.contract.version.is_made { bounded.route_layer(from_fn(compared)) } else { bounded };
        let tagged =
            if self.contract.write.shows_resource { compared.route_layer(from_fn(tagged_write)) } else { compared };
        let once = match self.contract.write.idempotency {
            Some(lease) => tagged.route_layer(from_fn_with_state(lease, idempotency::once)),
            None => tagged,
        };

        if *self.method() == Method::GET {
            return once;
        }

        once.route_layer(from_fn_with_state(self.contract.version, check_version))
    }
}

/// All the methods of one path, which answers `404` first when a value of it is not of its kind.
pub(super) fn checked(path: (Template, Vec<Kind>), service: MethodRouter) -> MethodRouter {
    service.layer(from_fn_with_state(Arc::new(path), check_values))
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
