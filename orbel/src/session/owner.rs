use serde::{Deserialize, Serialize};

/// Whose session it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Owner {
    pub(super) account: String,
    /// The mark of the account when its user signed in. Ending every session of the account gives it another one: which
    /// sessions end does not depend on when a server thinks that they started.
    pub(super) mark: Option<String>,
}

impl Owner {
    /// Tells whether the session goes on, from the mark that the account has now. The mark of an account outlives every
    /// session that it ended, so that an account without one has ended none that could go on.
    pub(super) fn is_current(&self, mark: Option<&str>) -> bool {
        mark.is_none() || self.mark.as_deref() == mark
    }
}

/// The key of the account in the store: its colon keeps it apart from the token of every session.
pub(super) fn key(account: &str) -> String {
    format!("account:{account}")
}
