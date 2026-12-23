//! Requests to an API without a server, for tests.
//!
//! ```
//! use orbel::testing::Client;
//! use orbel::{App, Config};
//!
//! fn api(config: Config) -> App {
//!     App::new(config)
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let client = Client::new(api).await?;
//! let health = client.get("/health").await?;
//!
//! assert_eq!(health.status(), 200);
//! # Ok(())
//! # }
//! ```

mod database;
mod form;

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ConnectInfo;
use http::header::{CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue};
use http::{Method, Request, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use crate::api::Api;
use crate::app::App;
use crate::config::{Config, Variables};
use database::TestDatabase;
pub use form::MultipartForm;

/// A client of the API at 127.0.0.1.
#[derive(Debug, Clone)]
pub struct Client {
    api: Api,
    headers: HeaderMap,
    /// The folder of the files that the API writes and its database, given up with the last clone of the client.
    _kept: Option<Arc<(TempDir, TestDatabase)>>,
}

/// What the API answered.
#[derive(Debug, Clone)]
pub struct Answer(http::Response<Bytes>);

impl Client {
    /// A client of the API that `api` declares, such as `app::api`, with nothing to clean: its migrations are applied
    /// to an empty database, and its files are in a folder of their own. Of the environment and of `.env`, only
    /// `DATABASE_URL` is read, for the engine of the database.
    ///
    /// With `SQLite`, the database is in memory. On `PostgreSQL` or `MySQL`, it is `app_test` beside the `app` of
    /// `DATABASE_URL`: the project creates it once, and one client has it at a time, so that a test drops its client
    /// before it makes another one.
    ///
    /// # Errors
    ///
    /// When a route can never answer as it is written, a migration fails, or the database of the tests does not answer:
    /// after a minute when another client keeps it.
    pub async fn new(api: impl FnOnce(Config) -> App) -> Result<Self, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let project = Variables::load(Path::new(".env"))?.get("DATABASE_URL")?.unwrap_or_default();
        let database = TestDatabase::new(&project).await?;
        let app = api(Config {
            database_url: database.url.clone(),
            cache_path: folder.path().join("cache"),
            upload_path: folder.path().join("uploads"),
            ..Config::default()
        });
        app.migrate().await?;

        Ok(Self { _kept: Some(Arc::new((folder, database))), ..Self::of(app.build()?) })
    }

    /// A client of an API that is already built, with its own settings.
    #[must_use]
    pub fn of(api: Api) -> Self {
        let headers = HeaderMap::from_iter([(HOST, HeaderValue::from_static("localhost"))]);

        Self { api, headers, _kept: None }
    }

    /// The API itself, such as to read the tables behind an answer.
    #[must_use]
    pub const fn api(&self) -> &Api {
        &self.api
    }

    /// The same client, which sends this header with every request.
    #[must_use]
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.insert(name, value);
        self
    }

    /// Sends `GET path`.
    ///
    /// # Errors
    ///
    /// When the path is not valid.
    pub async fn get(&self, path: &str) -> Result<Answer, Box<dyn Error>> {
        self.send(Request::get(path).body(Bytes::new())?).await
    }

    /// Sends `DELETE path`.
    ///
    /// # Errors
    ///
    /// When the path is not valid.
    pub async fn delete(&self, path: &str) -> Result<Answer, Box<dyn Error>> {
        self.send(Request::delete(path).body(Bytes::new())?).await
    }

    /// Sends `POST path` with a JSON body.
    ///
    /// # Errors
    ///
    /// When the path is not valid, or the body is no JSON.
    pub async fn post<T: Serialize + Sync>(&self, path: &str, body: &T) -> Result<Answer, Box<dyn Error>> {
        let request = json(Method::POST, path, body)?;

        self.send(request).await
    }

    /// Sends `POST path` with a form, as a page that sends files does.
    ///
    /// # Errors
    ///
    /// When the path is not valid.
    pub async fn post_form(&self, path: &str, form: MultipartForm) -> Result<Answer, Box<dyn Error>> {
        let request = Request::post(path).header(CONTENT_TYPE, MultipartForm::MEDIA_TYPE).body(form.finish())?;

        self.send(request).await
    }

    /// Sends `PUT path` with a JSON body.
    ///
    /// # Errors
    ///
    /// When the path is not valid, or the body is no JSON.
    pub async fn put<T: Serialize + Sync>(&self, path: &str, body: &T) -> Result<Answer, Box<dyn Error>> {
        let request = json(Method::PUT, path, body)?;

        self.send(request).await
    }

    /// Sends `PATCH path` with a JSON body.
    ///
    /// # Errors
    ///
    /// When the path is not valid, or the body is no JSON.
    pub async fn patch<T: Serialize + Sync>(&self, path: &str, body: &T) -> Result<Answer, Box<dyn Error>> {
        let request = json(Method::PATCH, path, body)?;

        self.send(request).await
    }

    /// Sends any request, with the headers of the client that it does not set itself.
    ///
    /// # Errors
    ///
    /// When the body of the answer is a stream that fails.
    pub async fn send(&self, mut request: Request<Bytes>) -> Result<Answer, Box<dyn Error>> {
        let own = std::mem::replace(request.headers_mut(), self.headers.clone());
        request.headers_mut().extend(own);
        request.extensions_mut().get_or_insert(ConnectInfo(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))));
        let (head, body) = self.api.clone().into_service().oneshot(request.map(Body::from)).await?.into_parts();

        Ok(Answer(http::Response::from_parts(head, to_bytes(body, usize::MAX).await?)))
    }
}

impl Answer {
    /// The status of the answer.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.0.status()
    }

    /// The first value of a header, when it is visible ASCII.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.0.headers().get(name)?.to_str().ok()
    }

    /// The body as it was sent.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        self.0.body()
    }

    /// The part of the JSON body at an RFC 6901 pointer, such as `/errors/email/0`: `null` when there is none.
    ///
    /// # Errors
    ///
    /// When the body is not JSON.
    pub fn at(&self, pointer: &str) -> serde_json::Result<Value> {
        self.json().map(|body: Value| body.pointer(pointer).cloned().unwrap_or_default())
    }

    /// The JSON of the body.
    ///
    /// # Errors
    ///
    /// When the body is not the JSON of a `T`.
    pub fn json<T: DeserializeOwned>(&self) -> serde_json::Result<T> {
        serde_json::from_slice(self.body())
    }
}

fn json<T: Serialize>(method: Method, path: &str, body: &T) -> Result<Request<Bytes>, Box<dyn Error>> {
    let content = Bytes::from(serde_json::to_vec(body)?);

    Ok(Request::builder().method(method).uri(path).header(CONTENT_TYPE, "application/json").body(content)?)
}
