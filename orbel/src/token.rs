//! The secrets that clients send, and what is stored of them.

use std::fmt::Write;
use std::io;

use sha2::{Digest, Sha256};

/// The random bytes of a token: 256 bits, beyond any guess.
const LENGTH: usize = 32;

/// A new token, of 64 hexadecimal digits.
pub(crate) fn random() -> io::Result<String> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes)?;

    Ok(hexadecimal(&bytes))
}

/// The first 128 bits of the SHA-256 of a token, enough that no other token gives them: an id that tells nothing of it.
pub(crate) fn id(token: &str) -> i128 {
    let mut id = [0; 16];
    id.iter_mut().zip(Sha256::digest(token)).for_each(|(place, byte)| *place = byte);

    i128::from_be_bytes(id)
}

/// The SHA-256 of a text or of a content, in 64 hexadecimal digits. A fast hash fits a random token, never a password.
pub(crate) fn sha256(text: impl AsRef<[u8]>) -> String {
    hexadecimal(&Sha256::digest(text))
}

pub(crate) fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut digits, byte| {
        // Writing to a String never fails.
        write!(digits, "{byte:02x}").unwrap_or_default();
        digits
    })
}
