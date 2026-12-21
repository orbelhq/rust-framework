use std::sync::Arc;

use serde_json::Value;

use crate::api::{Api, Core};
use crate::config::Config;
use crate::mcp::Toolbox;
use crate::middleware::{LocalOnly, Middleware, SharedMiddleware};
use crate::openapi::document;
use crate::reply::{Response, Result, json};
use crate::router::{Route, RouteError, Router, Tree};
use crate::session::SessionGuard;

/// An API being declared: its routes by version, and the middlewares around them.
///
/// ```
/// use orbel::{App, Config, Resource, Result, Router};
///
/// async fn ping((): ()) -> Result<Resource<&'static str>> {
///     Ok(Resource("pong"))
/// }
///
/// let api = App::new(Config::default()).version(1, Router::new(()).get("/ping", ping)).build();
/// assert!(api.is_ok());
/// ```
#[derive(Debug)]
pub struct App {
    config: Config,
    router: Router<()>,
}

impl App {
    /// An API without routes, but `GET /health`.
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self { config, router: Router::new(()) }
    }

    /// Runs a middleware around every request, those that no route matches too. The first one added runs first.
    #[must_use]
    pub fn middleware(self, middleware: impl Middleware) -> Self {
        Self { router: self.router.middleware(middleware), ..self }
    }

    /// Serves the routes under `/v{number}`. A path without a version takes that of the `Accept-Version` header.
    #[must_use]
    pub fn version<S>(self, number: u32, router: Router<S>) -> Self {
        Self { router: self.router.nest(&format!("/v{number}"), router), ..self }
    }

    /// Serves the routes without a version.
    #[must_use]
    pub fn routes<S>(self, router: Router<S>) -> Self {
        Self { router: self.router.merge(router), ..self }
    }

    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written.
    pub fn build(self) -> std::result::Result<Api, RouteError> {
        let Self { config, router } = self;
        let (declared, routes) = router.into_parts();
        let guard = SessionGuard::new(&config);
        let (openapi, toolbox) = described(&config, &routes)?;
        let middlewares = local_only(&config).into_iter().chain(declared).collect();
        let shown = config.debug.then(|| documentation(&openapi));
        let tree = Tree::new(routes.into_iter().map(|route| route.guarded(&guard)).chain(shown.into_iter().flatten()))?;

        Ok(Api::new(Core { config, middlewares, tree, toolbox, openapi, guard }))
    }
}

/// The document of the routes, and those that it describes to the agents.
fn described(config: &Config, routes: &[Route]) -> std::result::Result<(Arc<Value>, Toolbox), RouteError> {
    let openapi = Arc::new(document(config, routes));
    let toolbox = Toolbox::new(&openapi, routes)?;

    Ok((openapi, toolbox))
}

/// Refuses, in debug on a loopback address, a request of a web page that is not on localhost.
fn local_only(config: &Config) -> Option<SharedMiddleware> {
    if config.debug && config.address.ip().is_loopback() { Some(Arc::new(LocalOnly)) } else { None }
}

/// The route of the document, which the document does not show.
fn documentation(openapi: &Arc<Value>) -> Vec<Route> {
    let (_, routes) = Router::new(Arc::clone(openapi)).get("/openapi.json", show_openapi).into_parts();

    routes
}

async fn show_openapi(openapi: Arc<Value>) -> Result<Response> {
    json(&*openapi)
}
