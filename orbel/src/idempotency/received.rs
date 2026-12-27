use axum::body::Body;
use axum::extract::Request;
use serde_json::json;

use super::digest;
use crate::extract::{is_form, read_bytes, read_form};
use crate::input::Sent;
use crate::problem::Problem;
use crate::reply::Result;
use crate::token::sha256;

/// The request, whose body is whole, and the digest of what it holds. The bytes of a form change with its boundary: its
/// fields and the content of its files are what it asks for.
pub(super) async fn received(request: Request) -> Result<(Request, String)> {
    if is_form(request.headers()) { with_form(request).await } else { with_bytes(request).await }
}

async fn with_bytes(request: Request) -> Result<(Request, String)> {
    let (head, body) = request.into_parts();
    let content = read_bytes(Request::from_parts(head.clone(), body)).await?;
    let digest = sha256(&content);

    Ok((Request::from_parts(head, Body::from(content)), digest))
}

/// The files stay on the disk: the handler takes the form that was read here.
async fn with_form(request: Request) -> Result<(Request, String)> {
    let (mut head, body) = request.into_parts();
    let sent = read_form(Request::from_parts(head.clone(), body)).await?;
    let digest = form_digest(&sent).await?;
    head.extensions.insert(sent.shared());

    Ok((Request::from_parts(head, Body::empty()), digest))
}

async fn form_digest(sent: &Sent) -> Result<String> {
    let mut texts: Vec<_> = sent.texts.iter().collect();
    texts.sort_by_key(|(name, _)| name);
    let mut files = Vec::new();

    for (name, file) in &sent.files {
        files.push((name, file.digest().await.map_err(Problem::internal)?));
    }

    files.sort_unstable();
    Ok(digest(&json!([texts, files])))
}
