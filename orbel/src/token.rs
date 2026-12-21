use std::fmt::{self, Write};
use std::io;

use http::StatusCode;
use http::header::{HeaderValue, WWW_AUTHENTICATE};
use sha2::{Digest, Sha256};

use crate::extract::FromRequest;
use crate::openapi::Operation;
use crate::problem::Problem;
use crate::reply::Result;
use crate::request::Request;

/// The random bytes of a token: 256 bits, beyond any guess.
const LENGTH: usize = 32;

/// The secret that a client sends to prove who it is, such as that of a session or of an API key.
///
/// Give it to the client once, and store only its [`hash`](Self::hash): a copy of the database then opens no session.
/// Its `Debug` hides it.
///
/// ```
/// use orbel::Token;
///
/// # fn main() -> std::io::Result<()> {
/// let token = Token::random()?;
///
/// assert_eq!(token.expose().len(), 64);
/// assert_eq!(format!("{token:?}"), "Token(hidden)");
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// A new token, of 64 hexadecimal digits.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn random() -> io::Result<Self> {
        let mut bytes = [0; LENGTH];
        getrandom::fill(&mut bytes)?;

        Ok(Self(hexadecimal(&bytes)))
    }

    /// The token itself, for the answer that gives it to the client.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// What to store, and to look a token up by: its SHA-256, in 64 hexadecimal digits.
    ///
    /// A fast hash fits a random token, never a password.
    #[must_use]
    pub fn hash(&self) -> String {
        hexadecimal(&Sha256::digest(&self.0))
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(hidden)")
    }
}

/// The token of `Authorization: Bearer <token>`. A request without one answers `401`.
///
/// Any text is accepted here: look its [`hash`](Token::hash) up, and answer [`Bearer::refused`] when nothing has it.
///
/// ```
/// use orbel::{Bearer, Resource, Result, Token};
///
/// async fn whoami(known_hash: String, Bearer(token): Bearer) -> Result<Resource<&'static str>> {
///     if token.hash() == known_hash { Ok(Resource("Ada")) } else { Err(Bearer::refused()) }
/// }
///
/// # fn main() -> std::io::Result<()> {
/// let router = orbel::Router::new(Token::random()?.hash()).get("/me", whoami);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Bearer(pub Token);

impl Bearer {
    /// The `401` of a token that is unknown or expired: the client cannot tell which.
    #[must_use]
    pub fn refused() -> Problem {
        let challenge = "Bearer error=\"invalid_token\", error_description=\"The token is invalid or expired.\"";

        unauthorized("The token is invalid or expired.", HeaderValue::from_static(challenge))
    }
}

impl FromRequest for Bearer {
    async fn from_request(request: &mut Request) -> Result<Self> {
        let token = request.header("authorization").and_then(bearer_token).map(|text| Token(text.to_owned()));

        token.map(Self).ok_or_else(|| unauthorized("A bearer token is required.", HeaderValue::from_static("Bearer")))
    }

    fn describe(operation: &mut Operation<'_>) {
        operation.secured();
    }
}

/// The token after the scheme, whose case does not matter (RFC 9110).
fn bearer_token(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    let token = token.trim_matches(' ');

    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

fn unauthorized(detail: &str, challenge: HeaderValue) -> Problem {
    Problem::new(StatusCode::UNAUTHORIZED, detail).with_header(WWW_AUTHENTICATE, challenge)
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut digits, byte| {
        // Writing to a String never fails.
        write!(digits, "{byte:02x}").unwrap_or_default();
        digits
    })
}
