use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::config::Config;
use crate::outgoing::ApiService;

/// An API ready to answer. Its clones share the same routes and state.
#[derive(Clone)]
pub struct Api {
    pub(crate) service: ApiService,
    pub(crate) config: Arc<Config>,
    pub(crate) openapi: Arc<Value>,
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
