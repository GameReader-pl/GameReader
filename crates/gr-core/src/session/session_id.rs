use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

/// Unique identifier for a running `GameSession`. Minted once at session start
/// by the composition root and threaded through the session-span so every
/// `tracing` event emitted during the session carries the same id. The per
/// session log file lives at `<app_data_dir>/gamereader/sessions/<id>/session.log.jsonl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct SessionId(Uuid);

impl SessionId {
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

impl Default for SessionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::str::FromStr for SessionId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(SessionId::from_uuid)
    }
}
