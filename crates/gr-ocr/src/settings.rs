//! Re-exports of OCR settings types from `gr-core` plus a private
//! `PipelineSettings` projection used by the gr-ocr internals.

pub use gr_core::settings::{MatchStrategy, OcrSettings};

/// Snapshot of the per-tick OCR settings the pipeline reads each cycle.
/// Built from `OcrSettings` + `PresetOcrOverrides` via
/// `gr_core::effective_ocr_settings::effective` at session start.
#[derive(Debug, Clone)]
pub struct PipelineSettings {
    pub capture_interval_ms: u64,
    pub confidence_threshold: f32,
    pub min_text_length: u8,
    pub emission_similarity: f32,
    /// Consecutive frames a subtitle must repeat before the FSM emits it.
    /// `0` emits on the first detection (see [`OcrSettings::stable_frames`]).
    pub stable_frames: u8,
    /// See [`OcrSettings::adaptive_capture`].
    pub adaptive_capture: bool,
    /// See [`OcrSettings::backoff_after_quiet_ticks`].
    pub backoff_after_quiet_ticks: u32,
    /// See [`OcrSettings::backoff_max_interval_ms`].
    pub backoff_max_interval_ms: u64,
    /// Consecutive-skip budget for the hold gate, already collapsed from
    /// [`OcrSettings::hold_skip_detection`] + [`OcrSettings::hold_redetect_ticks`]:
    /// `0` means the gate is off, so call sites pass this straight to
    /// `crate::gates::hold_gate` without re-deciding the toggle.
    pub hold_max_skips: u16,
    pub match_strategy: MatchStrategy,
}

impl PipelineSettings {
    pub fn from_ocr_settings(settings: &OcrSettings) -> Self {
        Self {
            capture_interval_ms: u64::from(settings.capture_interval),
            confidence_threshold: settings.confidence_threshold,
            min_text_length: settings.min_text_length,
            emission_similarity: settings.emission_similarity,
            stable_frames: settings.stable_frames,
            adaptive_capture: settings.adaptive_capture,
            backoff_after_quiet_ticks: u32::from(settings.backoff_after_quiet_ticks),
            backoff_max_interval_ms: u64::from(settings.backoff_max_interval_ms),
            hold_max_skips: if settings.hold_skip_detection {
                settings.hold_redetect_ticks
            } else {
                0
            },
            match_strategy: settings.match_strategy,
        }
    }

    pub fn is_typewriter(&self) -> bool {
        matches!(self.match_strategy, MatchStrategy::Typewriter)
    }
}

impl Default for PipelineSettings {
    fn default() -> Self {
        Self::from_ocr_settings(&OcrSettings::default())
    }
}
