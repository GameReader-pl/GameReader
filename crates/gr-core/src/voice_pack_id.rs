use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

/// Stable per-pack UUID. Generated once by the pack author wizard and
/// persisted in `manifest.json`; the catalog install key is
/// `<repository>:<id>` so republishes preserve install identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct VoicePackId(Uuid);

impl VoicePackId {
    /// Generates a fresh random (v4) identifier.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Wraps an existing [`Uuid`] without re-generating one.
    pub fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }

    /// Borrows the underlying [`Uuid`].
    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl fmt::Display for VoicePackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
