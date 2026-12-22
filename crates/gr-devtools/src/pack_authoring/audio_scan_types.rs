use super::clips::ClipImportItem;
use serde::Serialize;
use specta::Type;

/// A source file without a subtitle association.
#[derive(Debug, Clone, Serialize, Type)]
pub struct UnmatchedClip {
    /// Absolute source path.
    pub source: String,
    /// Display filename.
    pub filename: String,
    /// Suggested identifier.
    pub id: String,
}

/// One proposed association, sampled before import.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AudioMappingPreview {
    /// Source filename (full path remains available for disambiguation).
    pub source: String,
    /// Existing subtitle identifier; never rewritten by audio import.
    pub id: String,
    /// Subtitle text in the document's fallback language.
    pub text: String,
    /// Whether this item will be decoded to shorten silence.
    pub trim_silence: bool,
    /// Whether this association replaces an existing clip.
    pub replaces_existing: bool,
}

/// Bounded scan result for the audio import workbench.
#[derive(Debug, Clone, Default, Serialize, Type)]
pub struct AudioScanSummary {
    /// Resolved batch-wide silence setting, including automatic codec-based defaults.
    pub trim_silence: bool,
    /// Discovered unique audio sources.
    pub scanned: u32,
    /// Sources associated with subtitles.
    pub matched: u32,
    /// Unprocessed sources whose output is already current.
    pub already_current: u32,
    /// Number of files to copy or encode.
    pub to_transcode: u32,
    /// Count of sources with no association.
    pub unmatched_total: u32,
    /// At most 200 unmatched sources.
    pub unmatched_sample: Vec<UnmatchedClip>,
    /// First 100 associations in import order.
    pub preview: Vec<AudioMappingPreview>,
    /// Blocking ambiguities or sequential count mismatch.
    pub problems: Vec<String>,
    /// Discovered Opus files.
    pub opus_count: u32,
    /// Number of existing clips replaced by the import.
    pub overwrite_count: u32,
    /// Fingerprint of the selected sources, subtitle document, and options.
    pub fingerprint: String,
}

/// Full server-side plan; only the bounded summary crosses IPC.
#[derive(Debug)]
pub struct AudioImportPlan {
    /// Reviewable summary.
    pub summary: AudioScanSummary,
    /// Files needing work, in the same order as the preview.
    pub items: Vec<ClipImportItem>,
}
