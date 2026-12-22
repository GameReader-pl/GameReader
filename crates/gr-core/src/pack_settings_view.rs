use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{HookMatchStrategy, OcrSettings, Preset, SoundSettings, VoicePackSettings};

/// Read model for the per-pack settings page: every layer the runtime merge
/// consults, plus the already-resolved effective values, so the frontend can
/// label each field *Domyślne / Z paczki / Twoje* and render a per-field
/// reset without re-deriving the merge in TypeScript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct PackSettingsView {
    /// The pack author's own `settings.json`, exactly as installed.
    pub author: VoicePackSettings,
    /// The user's own per-pack overrides, cleared on update or reinstall.
    pub user: VoicePackSettings,
    /// `effective_sound(global_sound, layered.sound)` — what an OCR or HOOK
    /// session actually plays at.
    pub effective_sound: SoundSettings,
    /// `effective(global_ocr, layered.ocr)` — what an OCR session actually
    /// runs at.
    pub effective_ocr: OcrSettings,
    /// The resolved HOOK matcher strategy (`layered.hook.match_strategy`
    /// falling back to [`HookMatchStrategy::default`]).
    pub hook_match_strategy: HookMatchStrategy,
    /// Whether the user has replaced the pack's ROI preset wholesale. `false`
    /// means the pack-authored preset (or its absence) is in effect.
    pub has_preset_override: bool,
    /// The ROI preset a session actually runs with: the user's replacement
    /// when present, otherwise the pack author's `preset.json`. `None` when
    /// the pack has no OCR capability at all.
    pub effective_preset: Option<Preset>,
}
