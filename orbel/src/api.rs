use std::fmt;
use std::sync::Arc;

use http::Method;
use serde_json::Value;

use crate::config::Config;
use crate::domain::DomainError;
use crate::outgoing::ApiService;
use crate::router::Route;
use crate::storage::{Seeds, Storage, seed};

/// A route that an [`Api`] answers, for a list of them such as that of `orbel routes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Its method.
    pub method: Method,
    /// Its path, such as `/v1/users/{id}`.
    pub path: String,
    /// The function that answers it, such as `app::users::handlers::show`.
    pub handler: &'static str,
    /// What it does, empty when the route does not say.
    pub summary: String,
    /// Whether an AI agent can call it with `POST /mcp`.
    pub is_tool: bool,
    /// The JSON Schema of its input: the parameters of its path and of its query string, and the fields of its body.
    pub input: Value,
}

impl Endpoint {
    pub(crate) fn new(route: &Route, input: Value) -> Self {
        Self {
            method: route.method().clone(),
            path: route.path().to_string(),
            handler: route.handler(),
            summary: route.summary_text().unwrap_or_default().to_owned(),
            is_tool: route.is_tool(),
            input,
        }
    }
}

/// An API ready to answer. Its clones share the same routes and state.
#[derive(Clone)]
pub struct Api {
    pub(crate) service: ApiService,
    pub(crate) config: Arc<Config>,
    pub(crate) openapi: Arc<Value>,
    pub(crate) endpoints: Arc<[Endpoint]>,
    pub(crate) storage: Storage,
    pub(crate) seeds: Arc<Seeds>,
}

impl Api {
    /// The settings of the API.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The `OpenAPI` 3.1 document of the routes. In debug, `GET /openapi.json` answers it.
    #[must_use]
    pub fn openapi(&self) -> &Value {
        &self.openapi
    }

    /// The routes, in the order of their declaration.
    #[must_use]
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    /// The tables of the API.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.storage
    }

    /// Runs the seeds, and gives the number of rows that each one added. When a row is refused, none is stored.
    ///
    /// # Errors
    ///
    /// That of the first row refused, or when the database does not answer.
    pub async fn seed(&self) -> Result<Vec<(String, u32)>, DomainError> {
        seed(&self.storage, &self.seeds).await
    }

    /// The API as a service of tower, for a server of your own. The server gives the address of the connection as
    /// [`ConnectInfo<SocketAddr>`](axum::extract::ConnectInfo). [`run`](Self::run) does both.
    #[must_use]
    pub fn into_service(self) -> ApiService {
        self.service
    }
}

impl fmt::Debug for Api {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Api").field("config", &self.config).finish_non_exhaustive()
    }
}
