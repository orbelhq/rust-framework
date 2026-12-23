use axum::extract::multipart::{Field, MultipartError};
use axum::extract::{FromRequest, Multipart, Request};
use http::StatusCode;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use tempfile::{NamedTempFile, TempPath};
use tokio::io::AsyncWriteExt;
use tokio::task::spawn_blocking;

use super::{FORM, in_time, is_form, readable, refused_media, time_to_read, too_large};
use crate::input::{Contracts, Sent};
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::Result;
use crate::upload::Upload;

/// The most fields that a form has.
const MAX_FIELDS: usize = 1000;
/// The most files that a form has.
const MAX_FILES: usize = 20;
/// The most bytes that the texts of a form have, 1 MB.
const MAX_TEXT_BYTES: usize = 1 << 20;

/// The validated `multipart/form-data` body, the last argument of a handler.
///
/// Its type derives `serde::Deserialize` and `schemars::JsonSchema`, and its files are fields of the type [`Upload`] or
/// [`Image`](crate::Image).
///
/// The files are written to the disk while they arrive, see [`Upload`].
///
/// A text becomes a number, a boolean or a list where the type asks for one, and an empty one was not sent. A field
/// has one file, the last one sent.
///
/// A body that is not a form answers `415`, an unreadable one `400`, one that takes longer than `READ_TIMEOUT` `408`,
/// and a wrong field `422` with every error. A form over 10 MB, 1000 fields, 20 files or 1 MB of texts answers `413`.
/// [`Route::max_body`](crate::Route::max_body) gives a route another limit than 10 MB.
///
/// ```
/// use orbel::{Created, Form, Image, Result, State, Uploads};
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Deserialize, JsonSchema)]
/// struct CreateAvatar {
///     avatar: Image,
/// }
///
/// async fn create(State(uploads): State<Uploads>, Form(input): Form<CreateAvatar>) -> Result<Created<String>> {
///     let path = uploads.store(input.avatar.0, "avatars").await?;
///
///     Ok(Created::at(format!("/files/{path}"), path))
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form<T>(pub T);

impl<T: DeserializeOwned + JsonSchema + 'static, S: Send + Sync> FromRequest<S> for Form<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, _: &S) -> Result<Self> {
        let contract = Contracts::find::<T>(request.extensions())?;
        readable(request.headers())?;

        if !is_form(request.headers()) {
            return Err(refused_media(request.method(), FORM));
        }

        contract.read_form(sent(request).await?).map(Self)
    }
}

impl<T: JsonSchema + 'static> Describe for Form<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.form::<T>();
        operation.refusal(StatusCode::BAD_REQUEST);
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// The form that an idempotent route has read, or else that of the body.
async fn sent(mut request: Request) -> Result<Sent> {
    match Sent::taken(&mut request) {
        Some(sent) => Ok(sent),
        None => read_form(request).await,
    }
}

/// The form of the body.
pub(crate) async fn read_form(request: Request) -> Result<Sent> {
    in_time(time_to_read(&request), read(request)).await
}

async fn read(request: Request) -> Result<Sent> {
    let mut parts = Multipart::from_request(request, &()).await.map_err(malformed)?;
    let mut received = Received::default();

    while let Some(part) = parts.next_field().await.map_err(unreadable)? {
        received.add(part).await?;
    }

    Ok(received.sent)
}

/// The part of a form that has arrived, with what its limits count.
#[derive(Default)]
struct Received {
    sent: Sent,
    fields: usize,
    files: usize,
    text_bytes: usize,
}

impl Received {
    async fn add(&mut self, part: Field<'_>) -> Result<()> {
        count(&mut self.fields, 1, MAX_FIELDS)?;
        let name = part.name().unwrap_or_default().to_owned();

        match part.file_name().map(str::to_owned) {
            Some(file_name) => self.add_file(name, file_name, part).await,
            None => self.add_text(name, part).await,
        }
    }

    async fn add_text(&mut self, name: String, mut part: Field<'_>) -> Result<()> {
        let mut text = Vec::new();

        while let Some(chunk) = part.chunk().await.map_err(unreadable)? {
            count(&mut self.text_bytes, chunk.len(), MAX_TEXT_BYTES)?;
            text.extend_from_slice(&chunk);
        }

        self.sent.texts.push((name, String::from_utf8(text).map_err(malformed)?));
        Ok(())
    }

    /// Keeps a file, but the one without a name that a browser sends when the user chose none.
    async fn add_file(&mut self, name: String, file_name: String, part: Field<'_>) -> Result<()> {
        if file_name.is_empty() {
            return Ok(());
        }

        count(&mut self.files, 1, MAX_FILES)?;
        let file = on_disk(part).await?;
        let file = spawn_blocking(|| Upload::received(file_name, file)).await.map_err(Problem::internal)?;
        self.sent.files.insert(name, file.map_err(Problem::internal)?);

        Ok(())
    }
}

/// Adds to a count, or refuses the body that goes over its limit.
fn count(total: &mut usize, more: usize, limit: usize) -> Result<()> {
    *total += more;

    if *total > limit { Err(too_large()) } else { Ok(()) }
}

/// Writes a file to the disk as it arrives: a file in the memory would let a few clients fill it.
async fn on_disk(mut part: Field<'_>) -> Result<TempPath> {
    let created = spawn_blocking(NamedTempFile::new).await.map_err(Problem::internal)?;
    let (file, path) = created.map_err(Problem::internal)?.into_parts();
    let mut file = tokio::fs::File::from_std(file);

    while let Some(chunk) = part.chunk().await.map_err(unreadable)? {
        file.write_all(&chunk).await.map_err(Problem::internal)?;
    }

    file.flush().await.map_err(Problem::internal)?;
    Ok(path)
}

fn unreadable(error: MultipartError) -> Problem {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { malformed(error) }
}

fn malformed(cause: impl std::error::Error + Send + Sync + 'static) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "The request body is not a valid multipart form.").with_cause(cause)
}
