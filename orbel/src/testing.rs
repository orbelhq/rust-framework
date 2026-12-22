//! Requests to an API without a server, for tests.
//!
//! ```
//! use orbel::testing::Client;
//! use orbel::{App, Config};
//!
//! # async fn health() -> Result<(), Box<dyn std::error::Error>> {
//! let client = Client::new(App::new(Config::default()).build()?);
//! let health = client.get("/health").await?;
//!
//! assert_eq!(health.status(), 200);
//! # Ok(())
//! # }
//! ```

mod form;

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ConnectInfo;
use http::header::{CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue};
use http::{Method, Request, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tower::ServiceExt;

use crate::api::Api;
pub use form::MultipartForm;

/// A client of the API at 127.0.0.1.
#[derive(Debug, Clone)]
pub struct Client {
    api: Api,
    headers: HeaderMap,
}

/// What the API answered.
#[derive(Debug, Clone)]
pub struct Answer(http::Response<Bytes>);

impl Client {
    /// A client of `api`, which sends the header `Host: localhost`.
    #[must_use]
    pub fn new(api: Api) -> Self {
        Self { api, headers: HeaderMap::from_iter([(HOST, HeaderValue::from_static("localhost"))]) }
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
