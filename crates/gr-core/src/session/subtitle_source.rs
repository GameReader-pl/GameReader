use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Which subtitle-detection strategy a session uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub enum SubtitleSource {
    /// OCR-based detection (capture + recognize + match against pack).
    Ocr,
    /// HOOK-based detection (a plugin DLL injected into the target process).
    Hook,
}

impl fmt::Display for SubtitleSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubtitleSource::Ocr => f.write_str("OCR"),
            SubtitleSource::Hook => f.write_str("HOOK"),
        }
    }
}
