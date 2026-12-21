use std::fmt::Display;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use super::FromRequest;
use crate::reply::Result;
use crate::request::Request;

/// The characters that a segment of a path cannot hold as they are.
const RESERVED: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// The path of the request, with its version, to link a resource that it created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target(String);

impl Target {
    /// The path of a member of this collection: `/v1/users/7` on `POST /v1/users`, for
    /// [`Created::new`](crate::Created::new).
    #[must_use]
    pub fn member(&self, key: impl Display) -> String {
        format!("{}/{}", self.0, encoded_segment(&key.to_string()))
    }
}

/// The text as one segment of a path.
pub(crate) fn encoded_segment(text: &str) -> String {
    utf8_percent_encode(text, RESERVED).to_string()
}

impl FromRequest for Target {
    async fn from_request(request: &mut Request) -> Result<Self> {
        Ok(Self(request.target().to_owned()))
    }
}
