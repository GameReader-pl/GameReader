use async_trait::async_trait;

use crate::voice_pack::VoicePack;
use crate::voice_pack_error::VoicePackError;
use crate::voice_pack_id::VoicePackId;

/// Persistence contract for installed voice packs. Implemented by
/// `SqlVoicePackRepository` in `gr-db`; consumed by the rest of the workspace
/// via static dispatch (`VoicePackLibrary<R: VoicePackRepository>`).
#[async_trait]
pub trait VoicePackRepository: Send + Sync {
    /// Lists every installed voice pack.
    async fn list(&self) -> Result<Vec<VoicePack>, VoicePackError>;
    /// Returns the pack with this id, or `None` when not installed.
    async fn find_by_id(&self, id: VoicePackId) -> Result<Option<VoicePack>, VoicePackError>;
    /// Looks up a pack by its blake3 `checksum`. Used by the import flow to
    /// short-circuit re-imports of identical content.
    async fn find_by_checksum(&self, checksum: &str) -> Result<Option<VoicePack>, VoicePackError>;
    /// Inserts (or replaces) a pack row. `checksum` is the dedup key.
    async fn insert(&self, pack: &VoicePack) -> Result<(), VoicePackError>;
    /// Deletes the pack row with this id. Returns `true` when a row was
    /// actually removed, `false` when it was already absent.
    async fn delete(&self, id: VoicePackId) -> Result<bool, VoicePackError>;
}
