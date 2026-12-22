//! Orbel, a framework for JSON APIs, organised by business domain.
//!
//! A route is one line, its handler a short async function: the framework validates the input, shapes the answer and
//! formats every error as RFC 9457 problem details.
//!
//! It stands on [Axum](axum): a handler is one of Axum, a middleware is a layer of tower.
//!
//! ```
//! use orbel::testing::Client;
//! use orbel::{App, Config, Created, Json, Router, Target};
//! use schemars::JsonSchema;
//! use serde::Deserialize;
//!
//! #[derive(Debug, Deserialize, JsonSchema)]
//! struct CreateGreeting {
//!     #[schemars(length(min = 1, max = 80))]
//!     name: String,
//! }
//!
//! async fn create(target: Target, Json(input): Json<CreateGreeting>) -> Created<String> {
//!     Created::new(target.member(1), format!("Hello {}", input.name))
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
//! let api = App::new(Config::default()).version(1, Router::new().post("/greetings", create)).build()?;
//! let created = Client::new(api).post("/v1/greetings", &serde_json::json!({ "name": "Ada" })).await?;
//!
//! assert_eq!(created.header("location"), Some("/v1/greetings/1"));
//! assert_eq!(created.body(), br#"{"data":"Hello Ada"}"#);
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
mod deprecation;
mod docs;
mod extract;
mod file;
mod gzip;
mod handler;
mod input;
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

pub use api::Api;
pub use app::App;
pub use axum;
pub use axum::extract::State;
pub use cache::Cache;
pub use client::ClientIp;
pub use conditional::Precondition;
pub use config::{Config, ConfigError, Secret, StorageDriver, Variables};
pub use database::Database;
pub use extract::{Form, Json, Path, Query, Target};
pub use handler::DescribeHandler;
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
pub use input::Patch;
pub use middleware::{Host, HostError, RateCounter, Throttle, cors};
pub use page::{Meta, Page, Paging};
pub use problem::Problem;
pub use reply::{Created, NoContent, Resource, Result};
pub use router::{RouteError, Router};
pub use session::{DatabaseSessions, Session, Sessions};
pub use storage::{JsonFolder, Model, Selection, Storage, StorageError, Table, Transaction, Values};
pub use tower_sessions_core::{ExpiredDeletion, SessionStore};
pub use upload::{Image, Upload, Uploads};
