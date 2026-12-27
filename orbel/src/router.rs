mod error;
mod kind;
mod method;
mod paths;
mod route;
mod service;
mod template;

use std::collections::BTreeMap;
use std::{fmt, mem};

use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use http::{HeaderValue, Method, StatusCode, Uri};

use crate::extract::{ACCEPT_PATCH, no_route};
use crate::problem::Problem;
use crate::reply::{NoContent, Result};

pub use error::RouteError;
pub(crate) use kind::Kind;
pub use method::{delete, get, patch, post, put};
pub(crate) use paths::Paths;
pub use route::Route;
pub use service::Middleware;
use service::{Wrap, checked, wrap};
pub(crate) use template::{Segment, Template};

/// The routes of a domain, a list of values that says everything it serves.
///
/// ```
/// use orbel::{Path, Resource, Routes, State, get};
///
/// async fn list(State(names): State<Vec<String>>) -> Resource<Vec<String>> {
///     Resource(names)
/// }
///
/// async fn show(State(names): State<Vec<String>>, Path(place): Path<usize>) -> Resource<Option<String>> {
///     Resource(names.get(place).cloned())
/// }
///
/// fn routes(names: Vec<String>) -> Routes {
///     Routes::new([
///         get("/names", list).summary("List the names"),
///         get("/names/{place}", show).summary("Show a name"),
///     ])
///     .with_state(names)
/// }
/// ```
///
/// A [`group`](Self::group) is a prefix and its guards around a list. A guard is written once, and no route inside can
/// miss it:
///
/// ```
/// # use orbel::{NoContent, Path, Routes, delete, post};
/// # async fn remove(Path(_): Path<i64>) -> NoContent { NoContent }
/// # async fn deactivate(Path(_): Path<i64>) -> NoContent { NoContent }
/// let routes: Routes = Routes::new([]).group(
///     "/users/{id}",
///     Routes::new([
///         delete("", remove).summary("Delete a user"),
///         post("/deactivate", deactivate).summary("Deactivate a user"),
///     ])
///     .require_session(),
/// );
/// ```
#[derive(Clone)]
pub struct Routes<S = ()> {
    list: Vec<Route<S>>,
    /// The middlewares around them all, the first one outermost.
    layers: Vec<Wrap>,
    is_private: bool,
}

impl<S: Clone + Send + Sync + 'static> Routes<S> {
    /// The routes, in the order of the documentation.
    #[must_use]
    pub fn new(routes: impl IntoIterator<Item = Route<S>>) -> Self {
        Self { list: routes.into_iter().collect(), layers: Vec::new(), is_private: false }
    }

    /// Adds other routes under a prefix, with their own guards inside those of this list.
    #[must_use]
    pub fn group(mut self, prefix: &str, routes: Self) -> Self {
        self.list.extend(routes.guarded().map(|route| route.under(prefix)));
        self
    }

    /// Answers every route only to a client that has a session: see [`Route::require_session`].
    #[must_use]
    pub fn require_session(self) -> Self {
        Self { is_private: true, ..self }
    }

    /// Runs a middleware around every route, those added later too. The first one declared is the outermost.
    #[must_use]
    pub fn layer(mut self, layer: impl Middleware) -> Self {
        self.layers.push(wrap(layer));
        self
    }

    /// Gives the handlers their state, such as the service of the domain, that they read with
    /// [`State`](crate::State).
    #[must_use]
    pub fn with_state<T>(self, state: S) -> Routes<T> {
        let Self { list, layers, is_private } = self;
        let list = list.into_iter().map(|route| route.with_state(state.clone())).collect();

        Routes { list, layers, is_private }
    }

    /// Each route, with the guards of the list.
    pub(crate) fn guarded(self) -> impl Iterator<Item = Route<S>> {
        let Self { list, layers, is_private } = self;

        list.into_iter().map(move |route| route.guarded(&layers, is_private))
    }
}

impl<S> fmt::Debug for Routes<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(&self.list).finish()
    }
}

/// The kinds of the parameters of each path, in their order.
pub(crate) type Kinds = BTreeMap<String, Vec<Kind>>;

/// The router of Axum, which answers `404` and `405` as problem details.
pub(crate) fn into_axum(routes: &[Route], kinds: &Kinds) -> axum::Router {
    let mut paths: BTreeMap<String, (Template, Option<HeaderValue>, MethodRouter)> = BTreeMap::new();

    for route in routes {
        let new = || (route.path().clone(), None, MethodRouter::new());
        let (_, patch, service) = paths.entry(route.path().to_string()).or_insert_with(new);
        *service = mem::take(service).merge(route.service());
        *patch = patch.take().or_else(|| route.patch_type());
    }

    let served = paths.into_iter().fold(axum::Router::new(), |router, (path, (template, patch, service))| {
        let kinds = kinds.get(&path).cloned().unwrap_or_default();

        router.route(&path, checked((template, kinds), service.fallback(refusal(patch))))
    });

    served.fallback(refuse_path)
}

async fn refuse_path(uri: Uri) -> Problem {
    no_route(uri.path())
}

/// The handler of the methods that a path does not take, which names the type that its `PATCH` does (RFC 5789 §3.1).
fn refusal(patch: Option<HeaderValue>) -> impl Fn(Method, Uri) -> BoxFuture<'static, Response> + Clone {
    move |method, uri| {
        let accepted = patch.clone().map(|media| [(ACCEPT_PATCH, media)]);

        async move { (accepted, refuse_method(method, uri).await).into_response() }.boxed()
    }
}

/// The answer on a path that does not take the method: `204` to `OPTIONS`, `405` to another one. Axum adds `Allow`.
pub(crate) async fn refuse_method(method: Method, uri: Uri) -> Result<NoContent> {
    if method == Method::OPTIONS {
        return Ok(NoContent);
    }

    let detail = format!("Method {method} is not allowed on \"{}\".", uri.path());
    Err(Problem::new(StatusCode::METHOD_NOT_ALLOWED, detail))
}
