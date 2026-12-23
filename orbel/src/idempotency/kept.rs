use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};

use crate::problem::Problem;
use crate::reply::Result;

/// The answer that a key keeps. Its bytes are in base64, as JSON holds only texts.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Kept {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Kept {
    /// The answer to keep, with a copy to send now: none for an error, whose key serves again.
    pub(super) async fn of(answer: Response) -> Result<(Option<Self>, Response)> {
        if answer.status().is_server_error() || answer.extensions().get::<Arc<Problem>>().is_some() {
            return Ok((None, answer));
        }

        let (head, body) = answer.into_parts();
        let body = to_bytes(body, usize::MAX).await.map_err(Problem::internal)?;
        let headers = head.headers.iter().map(|(name, value)| (name.to_string(), BASE64_STANDARD.encode(value)));
        let kept =
            Self { status: head.status.as_u16(), headers: headers.collect(), body: BASE64_STANDARD.encode(&body) };

        Ok((Some(kept), Response::from_parts(head, Body::from(body))))
    }

    fn answer(&self) -> std::result::Result<Response, Box<dyn std::error::Error + Send + Sync>> {
        let mut headers = HeaderMap::new();

        for (name, value) in &self.headers {
            headers.append(name.parse::<http::HeaderName>()?, BASE64_STANDARD.decode(value)?.try_into()?);
        }

        let body = Body::from(BASE64_STANDARD.decode(&self.body)?);
        Ok((StatusCode::from_u16(self.status)?, headers, body).into_response())
    }
}

impl IntoResponse for Kept {
    fn into_response(self) -> Response {
        self.answer().map_err(Problem::internal).into_response()
    }
}
