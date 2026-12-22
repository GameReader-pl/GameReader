use serde::{Deserialize, Serialize};
use specta::Type;

/// How selected source files are associated with subtitle entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AudioMappingMode {
    /// Match a source filename stem to an existing subtitle identifier.
    #[default]
    Id,
    /// Natural filename order paired with the subtitle document's entry order.
    Order,
}

/// Processing choices used identically for scan previews and imports.
#[derive(Debug, Clone, Deserialize, Serialize, Type)]
pub struct AudioImportOptions {
    /// Filename matching or sequential pairing.
    pub mapping: AudioMappingMode,
    /// One batch-wide silence option. `None` enables it if any source is not Opus.
    pub trim_silence: Option<bool>,
}

impl Default for AudioImportOptions {
    fn default() -> Self {
        Self {
            mapping: AudioMappingMode::Id,
            trim_silence: None,
        }
    }
}
