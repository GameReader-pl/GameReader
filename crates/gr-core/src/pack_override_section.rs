use serde::{Deserialize, Serialize};
use specta::Type;

/// Which slice of a pack's user overrides to reset back to the pack
/// author's value (or the domain default, if the pack author didn't set it
/// either).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum PackOverrideSection {
    /// Clears the user's sound overrides (`playback_speed`,
    /// `max_catch_up_speed`).
    Sound,
    /// Clears the user's OCR overrides.
    Ocr,
    /// Clears the user's HOOK match-strategy override.
    Hook,
    /// Clears the user's ROI preset replacement.
    Preset,
    /// Clears every user override for the pack.
    All,
}
