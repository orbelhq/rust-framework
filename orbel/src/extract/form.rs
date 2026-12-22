use axum::body::Bytes;
use axum::extract::multipart::{Field, MultipartError};
use axum::extract::{FromRequest, Multipart, Request};
use http::StatusCode;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;

use super::{FORM, in_time, media_type, too_large};
use crate::input::{Contracts, Sent};
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::Result;
use crate::upload::Upload;

/// The validated `multipart/form-data` body, the last argument of a handler.
///
/// Its type derives `serde::Deserialize` and `schemars::JsonSchema`, and its files are fields of the type [`Upload`] or
/// [`Image`](crate::Image).
///
/// A text becomes a number, a boolean or a list where the type asks for one, and an empty one was not sent. A field
/// has one file, the last one sent.
///
/// A body that is not a form answers `415`, an unreadable one `400`, one over 10 MB `413`, one that takes more than 30
/// seconds `408`, and a wrong field `422` with every error. The layer
/// [`DefaultBodyLimit`](axum::extract::DefaultBodyLimit) of Axum gives a route another limit than 10 MB.
///
/// ```
/// use orbel::{Created, Form, Image, Result, State, Target, Uploads};
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Deserialize, JsonSchema)]
/// struct CreateAvatar {
///     avatar: Image,
/// }
///
/// async fn create(
///     State(uploads): State<Uploads>,
///     target: Target,
///     Form(input): Form<CreateAvatar>,
/// ) -> Result<Created<String>> {
///     let path = uploads.store(input.avatar.0, "avatars").await?;
///
///     Ok(Created::new(target.member(1), path))
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form<T>(pub T);

impl<T: DeserializeOwned + JsonSchema + 'static, S: Send + Sync> FromRequest<S> for Form<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, _: &S) -> Result<Self> {
        let contract = Contracts::find::<T>(request.extensions())?;

        if media_type(request.headers()).is_none_or(|media| media != FORM) {
            return Err(Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send the body as multipart/form-data."));
        }

        contract.read_form(in_time(read(request)).await?).map(Self)
    }
}

impl<T: JsonSchema + 'static> Describe for Form<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.form::<T>();
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

async fn read(request: Request) -> Result<Sent> {
    let mut parts = Multipart::from_request(request, &()).await.map_err(malformed)?;
    let mut sent = Sent::default();

    while let Some(part) = parts.next_field().await.map_err(unreadable)? {
        keep(&mut sent, part).await.map_err(unreadable)?;
    }

    Ok(sent)
}

/// Adds a part of the form to those sent.
async fn keep(sent: &mut Sent, part: Field<'_>) -> std::result::Result<(), MultipartError> {
    let name = part.name().unwrap_or_default().to_owned();
    let file_name = part.file_name().map(str::to_owned);
    let content = part.bytes().await?;

    match file_name {
        Some(file_name) => sent.files.extend(chosen(name, file_name, content)),
        None => sent.texts.push((name, String::from_utf8_lossy(&content).into_owned())),
    }

    Ok(())
}

/// The file of a field, `None` for the one without a name that a browser sends when the user chose none.
fn chosen(field: String, name: String, content: Bytes) -> Option<(String, Upload)> {
    (!name.is_empty()).then(|| (field, Upload::new(name, content)))
}

fn unreadable(error: MultipartError) -> Problem {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { malformed(error) }
}

fn malformed(cause: impl std::error::Error + Send + Sync + 'static) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "The request body is not a valid multipart form.").with_cause(cause)
}
