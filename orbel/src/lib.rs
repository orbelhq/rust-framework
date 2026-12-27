//! Orbel, a framework for JSON APIs, organised by business domain.
//!
//! A route is one line, its handler a short async function: the framework validates the input, shapes the answer and
//! formats every error as RFC 9457 problem details.
//!
//! It stands on [Axum](axum): a handler is one of Axum, a middleware is a layer of tower.
//!
//! ```
//! use orbel::testing::Client;
//! use orbel::{App, Config, Json, Resource, Routes, post};
//! use schemars::JsonSchema;
//! use serde::Deserialize;
//!
//! #[derive(Debug, Deserialize, JsonSchema)]
//! struct GreetParams {
//!     #[schemars(length(min = 1, max = 80))]
//!     name: String,
//! }
//!
//! async fn greet(Json(params): Json<GreetParams>) -> Resource<String> {
//!     Resource(format!("Hello {}", params.name))
//! }
//!
//! fn routes(_: &App) -> Routes {
//!     Routes::new([post("/greetings", greet).summary("Greet someone")])
//! }
//!
//! fn api(config: Config) -> App {
//!     App::new(config).version(1, routes)
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
//! let client = Client::new(api).await?;
//! let greeting = client.post("/v1/greetings", &serde_json::json!({ "name": "Ada" })).await?;
//!
//! assert_eq!(greeting.body(), br#"{"data":"Hello Ada"}"#);
//! # Ok(())
//! # }
//! ```

mod api;
mod app;
mod cache;
mod client;
mod conditional;
mod config;
mod database;
mod date_time;
mod deprecation;
mod docs;
mod domain;
mod domains;
mod extract;
mod file;
mod gzip;
mod handler;
mod health;
mod idempotency;
mod input;
#[cfg(feature = "mcp")]
mod mcp;
mod middleware;
pub mod openapi;
mod outgoing;
mod page;
mod problem;
mod reply;
mod router;
mod server;
mod session;
mod storage;
pub mod testing;
mod token;
mod upload;
mod version;

pub use api::{Api, Endpoint};
pub use app::App;
pub use axum;
pub use axum::extract::State;
pub use cache::Cache;
pub use client::ClientIp;
pub use conditional::Precondition;
pub use config::{Config, ConfigError, Secret, Timeouts, Variables};
pub use database::{DatabaseUrl, DatabaseUrlError, Pool};
pub use date_time::DateTime;
pub use domain::{Changed, StoreError};
pub use domains::Domain;
pub use extract::{Form, Json, Path, Query};
pub use handler::{DescribeHandler, RouteHandler};
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
pub use idempotency::Actor;
pub use input::Patch;
pub use middleware::{Host, HostError, RateCounter, Throttle, cors};
pub use orbel_macros::project;
pub use page::{Meta, Page, Paging};
pub use problem::Problem;
pub use reply::{Accepted, Created, NoContent, Resource, Result, Versioned};
pub use router::{Middleware, Route, RouteError, Routes, delete, get, patch, post, put};
pub use session::{DatabaseSessions, Session, Sessions};
pub use storage::{
    Check, Connection, Fake, Id, Model, Seed, Seeder, Selection, Storage, StorageError, Table, Transaction, Values,
};
pub use tower_sessions_core::{ExpiredDeletion, SessionStore};
pub use upload::{Image, Upload, Uploads};
