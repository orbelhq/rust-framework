use axum::body::Bytes;
use http::header::{CONTENT_TYPE, HeaderName, HeaderValue};
use http::{Method, Request, request};
use serde::Serialize;

use super::{Answer, Client, Failure, MultipartForm};

/// One request of a [`Client`], with headers that the next one does not have.
///
/// ```
/// use orbel::testing::Client;
/// use orbel::{App, Method, header};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
/// let client = Client::new(App::new).await?;
/// let request = client.request(Method::GET, "/health").header(header::ACCEPT_ENCODING, "gzip");
///
/// assert_eq!(request.send().await?.status(), 200);
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
#[must_use = "a request does nothing until `send`"]
pub struct ClientRequest<'client> {
    client: &'client Client,
    head: request::Builder,
    body: serde_json::Result<Bytes>,
}

impl<'client> ClientRequest<'client> {
    pub(super) fn new(client: &'client Client, method: Method, path: &str) -> Self {
        Self { client, head: Request::builder().method(method).uri(path), body: Ok(Bytes::new()) }
    }

    /// Adds a header, which replaces that of the client: `header(header::IF_MATCH, "\"3\"")`.
    pub fn header<V>(self, name: HeaderName, value: V) -> Self
    where
        V: TryInto<HeaderValue, Error: Into<http::Error>>,
    {
        Self { head: self.head.header(name, value), ..self }
    }

    /// Sends this value as a JSON body.
    pub fn json<T: Serialize>(self, body: &T) -> Self {
        let head = self.head.header(CONTENT_TYPE, "application/json");

        Self { head, body: serde_json::to_vec(body).map(Bytes::from), ..self }
    }

    /// Sends a form, as a page that sends files does.
    pub fn form(self, form: MultipartForm) -> Self {
        Self { head: self.head.header(CONTENT_TYPE, MultipartForm::MEDIA_TYPE), body: Ok(form.finish()), ..self }
    }

    /// Sends the request.
    ///
    /// # Errors
    ///
    /// When the path or a header is not valid, or the body is no JSON.
    pub async fn send(self) -> Result<Answer, Failure> {
        self.client.send(self.head.body(self.body?)?).await
    }
}
