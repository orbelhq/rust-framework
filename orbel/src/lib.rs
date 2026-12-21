//! Orbel, a micro-framework for JSON APIs.
//!
//! A route is one line, its handler a short async function: the framework validates the input, shapes the answer and
//! formats every error as RFC 9457 problem details.
//!
//! ```
//! use orbel::testing::Client;
//! use orbel::{App, Body, Config, Created, Input, Result, Router, Target};
//!
//! #[derive(Debug, Input)]
//! struct CreateGreeting {
//!     #[input(max = 80)]
//!     name: String,
//! }
//!
//! async fn create((): (), target: Target, Body(input): Body<CreateGreeting>) -> Result<Created<String>> {
//!     Ok(Created::new(target.member(1), format!("Hello {}", input.name)))
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
//! let api = App::new(Config::default()).version(1, Router::new(()).post("/greetings", create)).build()?;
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
mod conditional;
mod config;
#[cfg(feature = "sqlx")]
mod database;
mod extract;
mod file;
mod handler;
pub mod input;
mod mcp;
mod middleware;
pub mod openapi;
mod outgoing;
mod page;
mod path;
mod problem;
mod proxy;
mod reply;
mod request;
mod router;
mod server;
mod session;
mod storage;
pub mod testing;
mod token;

pub use api::Api;
pub use app::App;
pub use cache::Cache;
pub use conditional::Precondition;
pub use config::{Config, ConfigError, Secret};
pub use extract::{Body, FromRequest, Path, Query, Target};
pub use handler::Handler;
pub use http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
pub use input::{Input, Patch};
pub use middleware::{Cors, Middleware, Next, Throttle};
pub use orbel_macros::{Choice, Input};
pub use page::{Meta, Page, Paging};
pub use problem::Problem;
pub use reply::{Created, NoContent, Reply, Resource, Response, Result, WithHeader};
pub use request::Request;
pub use router::{RouteError, Router};
pub use session::{Session, Sessions};
pub use storage::{Selection, Storage, StorageError, Table};
