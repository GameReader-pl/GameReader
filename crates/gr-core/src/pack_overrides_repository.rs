use async_trait::async_trait;

use crate::{PackIdentity, PackOverrides, SettingsError};

/// Persistence contract for user-authored per-pack overrides, keyed by the
/// pack's stable [`PackIdentity`]. Installation and removal clear this layer.
/// Implemented by `SqlPackOverridesStore` in `gr-db`; consumed by
/// `gr-tauri` via static dispatch.
#[async_trait]
pub trait PackOverridesRepository: Send + Sync {
    /// Loads the override row for `key`. Returns [`PackOverrides::default`]
    /// (empty) when no row exists yet.
    async fn load(&self, key: PackIdentity) -> Result<PackOverrides, SettingsError>;
    /// Persists `overrides` for `key` and returns the post-save value.
    async fn save(
        &self,
        key: PackIdentity,
        overrides: PackOverrides,
    ) -> Result<PackOverrides, SettingsError>;
    /// Deletes the override row for `key`, if any.
    async fn clear(&self, key: PackIdentity) -> Result<(), SettingsError>;
}
