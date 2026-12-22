use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::{
    DeveloperSettings, LibrarySettings, OcrSettings, OverlaySettings, ShortcutsSettings,
    SoundSettings, SystemSettings,
};

/// Aggregate of every persisted settings category. Returned by the single
/// `get_all_settings` Tauri command and mutated per-category by the
/// category-specific `update_*` commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct AllSettings {
    /// Cross-cutting global toggles (`check_updates_automatically`, `minimize_to_tray`).
    pub system: SystemSettings,
    /// Global audio settings (volume / ducking / sfx). Speed is per-pack —
    /// see [`crate::PackOverrides`].
    pub sound: SoundSettings,
    /// Baseline OCR pipeline settings, consumed by dev tools and as the
    /// fallback layer under a pack's own OCR tuning — see
    /// [`crate::PackOverrides`]. No longer user-editable directly.
    pub ocr: OcrSettings,
    /// Overlay window settings (enabled / mode / content toggles).
    pub overlay: OverlaySettings,
    /// Developer-mode toggle.
    pub developer: DeveloperSettings,
    /// Global keyboard shortcuts.
    pub shortcuts: ShortcutsSettings,
    /// Voice-pack library storage location.
    pub library: LibrarySettings,
}
