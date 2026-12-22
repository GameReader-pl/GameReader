use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Why an update operation failed, in terms the frontend can explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateErrorKind {
    /// The release channel answered but offers no release for this install.
    NotPublished,
    /// The release channel or the download could not be reached.
    Network,
    /// The downloaded package is not the one the publisher signed.
    Signature,
    /// The user declined a system prompt (UAC, Microsoft Store).
    Cancelled,
    /// Installing closes the app, so it is refused during a session.
    SessionActive,
    /// Installing closes the app, so it is refused while pack files are being
    /// moved, imported or built.
    PackWorkActive,
    /// Any other failure; the detail explains it.
    Other,
}

/// A failed update operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateError {
    /// Failure category. User-facing copy is chosen from this.
    pub kind: UpdateErrorKind,
    /// Raw diagnostic text from the adapter.
    pub detail: String,
}

impl UpdateError {
    /// Builds an error from its category and diagnostic text.
    #[must_use]
    pub fn new(kind: UpdateErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for UpdateError {}
