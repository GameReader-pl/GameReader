use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use crate::VoicePackId;

/// Stable per-pack identity used to key user-authored overrides
/// ([`crate::PackOverrides`]) while the pack is installed.
///
/// Deliberately distinct from [`VoicePackId`]: that id is minted fresh at
/// every install. `PackIdentity` wraps the pack author's stable
/// `manifest.json` `id`. Packs installed before this type existed carry a nil
/// `manifest_id`; those fall back to `VoicePackId` via [`Self::from_pack`]
/// until the next reinstall gives them a real one.
/// The persistence layer clears overrides on install and uninstall, including
/// replacement installs during a version update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct PackIdentity(Uuid);

impl PackIdentity {
    /// Wraps an existing [`Uuid`] (typically `manifest.json`'s `id`).
    pub fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }

    /// Resolves the override key for an installed pack: the manifest id when
    /// present, otherwise the install-time [`VoicePackId`] as a fallback for
    /// packs installed before `manifest_id` existed.
    pub fn from_pack(manifest_id: Uuid, install_id: VoicePackId) -> Self {
        if manifest_id.is_nil() {
            Self(*install_id.as_uuid())
        } else {
            Self(manifest_id)
        }
    }
}

impl fmt::Display for PackIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
