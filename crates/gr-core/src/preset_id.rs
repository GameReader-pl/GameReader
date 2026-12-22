use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

/// Stable identifier for an installed preset. UUID v4, surfaced as a
/// lowercase hyphenated string. Parses any string that round-trips through
/// `Uuid::parse_str`; rejects everything else at the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct PresetId(String);

impl PresetId {
    /// Generates a fresh random (v4) identifier formatted as a lowercase
    /// hyphenated UUID string.
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    /// Parses a stored identifier. Returns `None` if the string is not a UUID.
    pub fn from_string(value: &str) -> Option<Self> {
        Uuid::parse_str(value).ok()?;
        Some(Self(value.to_owned()))
    }

    /// Returns the underlying hyphenated UUID string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for PresetId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for PresetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::PresetId;

    #[test]
    fn new_is_uuid() {
        let id = PresetId::new();
        assert!(PresetId::from_string(id.as_str()).is_some());
    }

    #[test]
    fn rejects_non_uuid_strings() {
        assert!(PresetId::from_string("not-a-uuid").is_none());
        assert!(PresetId::from_string("").is_none());
        assert!(PresetId::from_string("kebab-case").is_none());
    }
}
