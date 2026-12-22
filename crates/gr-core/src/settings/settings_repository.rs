use async_trait::async_trait;

use crate::settings::all_settings::AllSettings;
use crate::settings::developer_settings::DeveloperSettings;
use crate::settings::error::SettingsError;
use crate::settings::library_settings::LibrarySettings;
use crate::settings::overlay_settings::OverlaySettings;
use crate::settings::shortcuts_settings::ShortcutsSettings;
use crate::settings::sound_settings::SoundSettings;
use crate::settings::system_settings::SystemSettings;

/// Persistence contract for application settings. Implemented by
/// `SqlSettingsRepository` in `gr-db`; consumed by `gr-tauri` via static
/// dispatch. Each `update_*` round-trips the persisted value back so the
/// caller can read post-save defaults / healed fields.
#[async_trait]
pub trait SettingsRepository: Send + Sync {
    /// Loads every persisted category. Missing / malformed rows heal to
    /// each category's `Default`.
    async fn load_all(&self) -> Result<AllSettings, SettingsError>;
    /// Persists `system` and returns the post-save value.
    async fn update_system(&self, s: SystemSettings) -> Result<SystemSettings, SettingsError>;
    /// Persists `sound` and returns the post-save value.
    async fn update_sound(&self, s: SoundSettings) -> Result<SoundSettings, SettingsError>;
    /// Persists `overlay` and returns the post-save value.
    async fn update_overlay(&self, s: OverlaySettings) -> Result<OverlaySettings, SettingsError>;
    /// Persists `developer` and returns the post-save value.
    async fn update_developer(
        &self,
        s: DeveloperSettings,
    ) -> Result<DeveloperSettings, SettingsError>;
    /// Loads the shortcuts blob (separate from `load_all` for hot-reload).
    async fn load_shortcuts(&self) -> Result<ShortcutsSettings, SettingsError>;
    /// Persists shortcuts after [`ShortcutsSettings::validate`] runs.
    async fn update_shortcuts(
        &self,
        s: ShortcutsSettings,
    ) -> Result<ShortcutsSettings, SettingsError>;
    /// Persists `library` and returns the post-save value.
    async fn update_library(&self, s: LibrarySettings) -> Result<LibrarySettings, SettingsError>;
}
