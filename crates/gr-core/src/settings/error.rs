use serde::{Deserialize, Serialize};
use specta::Type;

use crate::line_appearance::MAX_APPEARANCE_COLORS;
use crate::multi_line_tracking::{COALESCE_FRAMES_MAX, FORGET_FRAMES_MAX, FORGET_FRAMES_MIN};
use crate::speaker_label::MAX_LINE_COLORS;

const MAX_ROI_NAME_LEN: usize = 128;

/// Single error type for every settings category, raised by `validate()` on
/// each struct and at the `gr-tauri` command boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub enum SettingsError {
    /// `volume` outside `0..=200`.
    VolumeOutOfRange {
        /// Offending volume value.
        value: u8,
    },
    /// `playback_speed` / `max_catch_up_speed` outside `0.8..=1.8`.
    PlaybackSpeedOutOfRange {
        /// Offending speed value.
        value: f32,
    },
    /// `mute_level` outside `0..=100`.
    MuteLevelOutOfRange {
        /// Offending mute level.
        value: u8,
    },
    /// `capture_interval` outside `100..=1000`.
    CaptureIntervalOutOfRange {
        /// Offending capture interval in milliseconds.
        value: u16,
    },
    /// `confidence_threshold` outside `0.0..=1.0`.
    ConfidenceThresholdOutOfRange {
        /// Offending confidence threshold.
        value: f32,
    },
    /// `min_text_length` outside `1..=64`.
    MinTextLengthOutOfRange {
        /// Offending minimum text length.
        value: u8,
    },
    /// `emission_similarity` outside `0.0..=1.0`.
    EmissionSimilarityOutOfRange {
        /// Offending similarity value.
        value: f32,
    },
    /// `stable_frames` outside `0..=5`.
    StableFramesOutOfRange {
        /// Offending stable frames count.
        value: u8,
    },
    /// `backoff_after_quiet_ticks` outside `1..=600`.
    BackoffAfterQuietTicksOutOfRange {
        /// Offending backoff ticks.
        value: u16,
    },
    /// `backoff_max_interval_ms` outside `100..=5000`.
    BackoffMaxIntervalOutOfRange {
        /// Offending backoff ceiling in milliseconds.
        value: u16,
    },
    /// `hold_redetect_ticks` outside `1..=40`.
    HoldRedetectTicksOutOfRange {
        /// Offending forced-redetect budget in ticks.
        value: u16,
    },
    /// Two shortcut bindings resolve to the same accelerator.
    ShortcutConflict {
        /// The conflicting accelerator string.
        accelerator: String,
    },
    /// Shortcut accelerator string is empty or otherwise invalid.
    InvalidAccelerator,
    /// A persisted shortcut references an action the current binary does not know.
    UnknownShortcutAction {
        /// The unrecognised action name.
        action: String,
    },
    /// The internal overlay mode is not yet wired up to a presenter.
    OverlayModeUnavailable,
    /// ROI name is empty after trimming.
    RoiNameEmpty,
    /// ROI name exceeds the maximum length.
    RoiNameTooLong {
        /// Maximum allowed length, in characters.
        max: usize,
    },
    /// ROI rect is not in normalized `[0.0, 1.0]` coordinates.
    RoiRectOutOfRange,
    /// ROI anchored reference frame has a zero width or height.
    RoiReferenceFrameInvalid {
        /// Reported width.
        width: u32,
        /// Reported height.
        height: u32,
    },
    /// A center-line band has invalid geometry: ratios must be finite,
    /// `start_ratio` in `[0.0, 1.0]`, `width_ratio` in `(0.0, 1.0]`, and their
    /// sum at most `1.0` so the band stays inside the ROI.
    RoiCenterLineBandInvalid {
        /// Zero-based index of the offending band.
        index: usize,
    },
    /// A ROI's multi-line tracking config is out of range — see
    /// [`crate::MultiLineTracking`] for each field's bounds.
    RoiMultiLineInvalid {
        /// Name of the offending field (`coalesce_frames` / `forget_frames`).
        field: &'static str,
    },
    /// A custom speaker-label pattern is malformed, or there are too many.
    RoiSpeakerPatternInvalid {
        /// Zero-based index of the offending pattern.
        index: usize,
        /// What is wrong with it.
        reason: String,
    },
    /// A ROI's speaker-label colour rule is out of range — see
    /// [`crate::SpeakerLineColor`].
    RoiSpeakerColorInvalid {
        /// Name of the offending field (`min_ratio` / `colors`).
        field: &'static str,
    },
    /// The speaker-label colour rule cannot be combined with a `rotate`
    /// preprocessing step: line boxes could no longer be mapped back onto the
    /// captured colours.
    RoiSpeakerColorWithRotation,
    /// A ROI's line-appearance check is out of range — see
    /// [`crate::LineAppearance`].
    RoiLineAppearanceInvalid {
        /// Name of the offending field (`ink.min_ratio`, `ink.colors`,
        /// `background.colors` or `height`).
        field: &'static str,
    },
    /// The line-appearance check cannot be combined with a `rotate`
    /// preprocessing step: line boxes could no longer be mapped back onto the
    /// captured colours.
    RoiLineAppearanceWithRotation,
    /// A preprocessing step failed [`crate::PreprocessingStep::validate`].
    InvalidPreprocessingStep(String),
    /// Generic settings-level constraint violation (used for invariants
    /// like `backoff_max_interval_ms >= capture_interval`).
    Constraint(String),
    /// Wrapped database error from `gr-db`.
    Database(String),
}

impl SettingsError {
    /// Wraps a driver error with the originating `table` name. Used by
    /// `gr-db` at the persistence boundary.
    pub fn database(table: &'static str, e: impl std::fmt::Display) -> Self {
        SettingsError::Database(format!("{table}: {e}"))
    }
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsError::VolumeOutOfRange { value } => {
                write!(f, "volume {value} is out of range (0..=200)")
            }
            SettingsError::PlaybackSpeedOutOfRange { value } => {
                write!(
                    f,
                    "playback speed {value} is out of range ({}..={})",
                    crate::settings::sound_settings::PLAYBACK_SPEED_MIN,
                    crate::settings::sound_settings::PLAYBACK_SPEED_MAX
                )
            }
            SettingsError::MuteLevelOutOfRange { value } => {
                write!(f, "mute level {value} is out of range (0..=100)")
            }
            SettingsError::CaptureIntervalOutOfRange { value } => {
                write!(f, "capture interval {value} is out of range (100..=1000)")
            }
            SettingsError::ConfidenceThresholdOutOfRange { value } => {
                write!(
                    f,
                    "confidence threshold {value} is out of range (0.0..=1.0)"
                )
            }
            SettingsError::MinTextLengthOutOfRange { value } => {
                write!(f, "min text length {value} is out of range (1..=64)")
            }
            SettingsError::EmissionSimilarityOutOfRange { value } => {
                write!(f, "emission similarity {value} is out of range (0.0..=1.0)")
            }
            SettingsError::StableFramesOutOfRange { value } => {
                write!(f, "stable frames {value} is out of range (0..=5)")
            }
            SettingsError::BackoffAfterQuietTicksOutOfRange { value } => {
                write!(
                    f,
                    "backoff_after_quiet_ticks {value} is out of range (1..=600)"
                )
            }
            SettingsError::BackoffMaxIntervalOutOfRange { value } => {
                write!(
                    f,
                    "backoff_max_interval_ms {value} is out of range (100..=5000)"
                )
            }
            SettingsError::HoldRedetectTicksOutOfRange { value } => {
                write!(f, "hold_redetect_ticks {value} is out of range (1..=40)")
            }
            SettingsError::ShortcutConflict { accelerator } => {
                write!(f, "shortcut accelerator `{accelerator}` is already in use")
            }
            SettingsError::InvalidAccelerator => {
                write!(f, "shortcut accelerator must be non-empty")
            }
            SettingsError::UnknownShortcutAction { action } => {
                write!(f, "unknown shortcut action `{action}`")
            }
            SettingsError::OverlayModeUnavailable => {
                write!(f, "internal overlay mode is not available")
            }
            SettingsError::RoiNameEmpty => {
                write!(f, "ROI name must not be empty")
            }
            SettingsError::RoiNameTooLong { max } => {
                write!(f, "ROI name must be at most {max} characters")
            }
            SettingsError::RoiRectOutOfRange => {
                write!(f, "ROI rect must be in normalized [0.0, 1.0] coordinates")
            }
            SettingsError::RoiReferenceFrameInvalid { width, height } => {
                write!(
                    f,
                    "ROI reference frame must be at least 1x1, got {width}x{height}"
                )
            }
            SettingsError::RoiCenterLineBandInvalid { index } => {
                write!(
                    f,
                    "center-line band {index} must have start_ratio in [0, 1], \
                     width_ratio in (0, 1], and start_ratio + width_ratio at most 1"
                )
            }
            SettingsError::RoiMultiLineInvalid { field } => {
                write!(
                    f,
                    "multi-line tracking field `{field}` is out of range \
                     (coalesce_frames at most {COALESCE_FRAMES_MAX}, \
                     forget_frames in [{FORGET_FRAMES_MIN}, {FORGET_FRAMES_MAX}])"
                )
            }
            SettingsError::RoiSpeakerPatternInvalid { index, reason } => {
                write!(f, "speaker-label pattern {index} is invalid: {reason}")
            }
            SettingsError::RoiSpeakerColorInvalid { field } => {
                write!(
                    f,
                    "speaker-label colour field `{field}` is out of range                      (min_ratio in (0, 1], at most {MAX_LINE_COLORS} colours)"
                )
            }
            SettingsError::RoiSpeakerColorWithRotation => {
                write!(
                    f,
                    "speaker-label colour filtering cannot be combined with a rotate step"
                )
            }
            SettingsError::RoiLineAppearanceInvalid { field } => {
                write!(
                    f,
                    "line-appearance field `{field}` is out of range (ratios in [0, 1],                      min height at most max height, at most {MAX_APPEARANCE_COLORS} colours)"
                )
            }
            SettingsError::RoiLineAppearanceWithRotation => {
                write!(
                    f,
                    "line-appearance filtering cannot be combined with a rotate step"
                )
            }
            SettingsError::InvalidPreprocessingStep(message) => {
                write!(f, "invalid preprocessing step: {message}")
            }
            SettingsError::Constraint(message) => {
                write!(f, "settings constraint violation: {message}")
            }
            SettingsError::Database(message) => {
                write!(f, "settings database error: {message}")
            }
        }
    }
}

impl std::error::Error for SettingsError {}

pub(super) fn roi_name_max_len() -> usize {
    MAX_ROI_NAME_LEN
}
