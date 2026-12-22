use serde::{Deserialize, Serialize};
use specta::Type;

/// Human-readable name for a domain entity (e.g. a voice pack). Newtype over a
/// non-empty `String`; empty / whitespace-only inputs are rejected at the
/// boundary by the parser that produces this type.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct Name(String);

impl Name {
    /// Wraps any string-shaped value. Callers must enforce non-emptiness at
    /// their own boundary; this constructor does not validate.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
