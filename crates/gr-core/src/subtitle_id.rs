use serde::Serialize;
use specta::Type;

/// Stable identifier for a single subtitle entry inside a pack. Authored in
/// `subtitles.json`; opaque to the runtime — kept as a string so pack
/// authors can use kebab-slugs, UUIDs, or anything else as long as it is
/// unique within the pack.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Type)]
pub struct SubtitleId(String);

impl SubtitleId {
    /// Wraps any string-shaped value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
