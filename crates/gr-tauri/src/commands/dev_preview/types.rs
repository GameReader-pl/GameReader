//! Domain + error types for the dev preview commands.

use std::fmt;

use gr_core::PresetId;
use serde::Serialize;
use specta::Type;

/// One recognised line from the dev preview, returned alongside the timings.
#[derive(Debug, Clone, Serialize, Type)]
pub struct PreviewLine {
    pub text: String,
    pub confidence: f32,
    pub bbox: Option<[f64; 4]>,
    /// What the line looks like on the raw capture (text colour, background,
    /// height share), so the preset editor can learn a line-appearance check
    /// from it. Only the ROI preview fills it.
    pub appearance: Option<gr_ocr::line_appearance::LineMeasurement>,
}

/// A recognised line the ROI's line-appearance check removed.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppearanceRejectedLine {
    pub line: PreviewLine,
    /// The first condition the line failed.
    pub miss: gr_ocr::line_appearance::AppearanceMiss,
}

/// Result of [`crate::commands::dev_preview::ocr_preview::dev_ocr_preview`].
/// All timings are wall-clock durations in milliseconds and live inside
/// `timings` (single source of truth — the top-level `capture_ms` /
/// `total_ms` shadow fields are kept for backwards compatibility).
/// When the per-line gate drops every recognised line, the first rejected
/// sample is reported via `rejected_text` / `rejected_confidence` so the UI
/// can show why nothing was emitted.
#[derive(Debug, Clone, Serialize, Type)]
pub struct PreviewResult {
    /// The line the emission gate actually emitted this frame (after FSM +
    /// dedup). Empty when the frame was deduped/gated — that is expected on
    /// repeated subtitles and is *not* an error.
    pub recognized: Vec<PreviewLine>,
    /// Every line the recognizer read this frame, before the per-line gates,
    /// FSM, and dedup. The dev preview shows this so the operator always sees
    /// what OCR read even when emission dropped the frame. Empty only when
    /// recognition did not run (signal-mask / pHash / no detected crops).
    pub recognized_raw: Vec<PreviewLine>,
    pub rejected_text: Option<String>,
    pub rejected_confidence: Option<f32>,
    /// Which gate discarded `rejected_text`, so the workbench can distinguish
    /// a mis-placed center-line band from a length/confidence miss.
    pub rejected_reason: Option<gr_ocr::RejectReason>,
    pub capture_ms: f64,
    pub total_ms: f64,
    pub timings: gr_ocr::PreviewTimings,
    /// Base64 PNG of the raw ROI region straight from screen capture (Stage 0).
    pub captured_png: String,
    /// Base64 PNG of the Stage-2 preprocessed ROI fed to detection. `None`
    /// when the signal-mask gate dropped the frame before preprocessing ran.
    pub preprocessed_png: Option<String>,
    /// Base64 PNGs of the Stage-4a detection crops — the exact images handed
    /// to Stage-4b recognition. Empty when detection found no text regions.
    pub det_crop_pngs: Vec<String>,
    /// Which stage decided this frame and the verdict on every detected line,
    /// so the workbench can say exactly why a line was not emitted.
    pub diagnostics: gr_ocr::FrameDiagnostics,
    /// The signal mask's figures for this frame. `None` when the ROI has no
    /// `signal_detection`.
    pub signal_diagnostics: Option<SignalDiagnostics>,
    /// Matching pixels per signal, in `signal_detection.signals` order. Empty
    /// when the ROI has no `signal_detection`.
    pub signal_pixel_counts: Vec<u32>,
}

/// Result of
/// [`crate::commands::dev_preview::roi_preview::dev_roi_preview_from_image`].
/// `after_png` is the submitted frame with the ROI region overwritten by the
/// preprocessed crop, as a base64-encoded PNG at the source resolution. The
/// caller already holds the unmodified frame, so it is not echoed back: the
/// editor previews on every committed change and re-encoding a full frame
/// each time was most of the command's cost. `after_png` is `None` when
/// `signal_blocked` is `true`, because the signal-mask gate dropped the frame
/// before preprocessing ran; the operator can hover the panel to see
/// `signal_pixel_count`. `ocr_error` is `Some` when the OCR engine could not
/// run — `after_png` is still returned so the operator can verify the ROI and
/// preprocessing visually.
#[derive(Debug, Clone, Serialize, Type)]
pub struct RoiPreviewResult {
    pub after_png: Option<String>,
    pub recognized: Vec<PreviewLine>,
    pub rejected_text: Option<String>,
    pub rejected_confidence: Option<f32>,
    /// Which gate discarded `rejected_text`, so the workbench can distinguish
    /// a mis-placed center-line band from a length/confidence miss.
    pub rejected_reason: Option<gr_ocr::RejectReason>,
    pub ocr_error: Option<String>,
    pub signal_blocked: bool,
    pub signal_pixel_count: u32,
    /// Per-signal pixel count, one entry per `roi.signal_detection.signals[i]`
    /// in order. Empty when `signal_detection` is `None` or `signals` is empty.
    /// Carries the per-row badge data for the preset creator's signal list.
    pub signal_pixel_counts: Vec<u32>,
    /// Full signal-mask account of this frame (floor, ceilings, exclusions,
    /// verdict). `None` when the ROI has no `signal_detection`.
    pub signal_diagnostics: Option<SignalDiagnostics>,
    /// Every line the line-appearance check removed this frame, in reading
    /// order. Reported even when other lines were kept, unlike
    /// `rejected_text`, because a plate next to real subtitles is exactly the
    /// case the author needs to see.
    pub appearance_rejected: Vec<AppearanceRejectedLine>,
}

/// Why the signal mask let a frame through or not, for the preset editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignalGateVerdict {
    /// Enough subtitle-coloured pixels and no ceiling crossed.
    Pass,
    /// Too few matching pixels.
    BelowFloor,
    /// The signal at `signal` covers more of the ROI than its ceiling.
    AboveCeiling { signal: u32 },
    /// The ROI uses variants and none of them holds.
    NoVariant,
}

/// One term of a variant on this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct TermDiagnostics {
    /// Pixels matching any of the term's signals (exclusions removed).
    pub count: u32,
    /// The term's floor in pixels.
    pub floor: u32,
    /// The term's ceiling in pixels, `null` without one.
    pub ceiling: Option<u32>,
}

/// One variant on this frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct VariantDiagnostics {
    /// Its terms, in order.
    pub terms: Vec<TermDiagnostics>,
    /// Whether every term holds.
    pub holds: bool,
}

/// The signal mask's full-scan figures for one frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SignalDiagnostics {
    /// Pixels matching at least one signal (excluded colours removed).
    pub union: u32,
    /// Pixels ignored because they match an excluded colour.
    pub excluded: u32,
    /// Pixels in the ROI crop.
    pub total: u32,
    /// The floor in pixels for this crop (`min_ratio` applied).
    pub floor: u32,
    /// Per-signal ceilings in pixels, `null` where a signal has none.
    pub ceilings: Vec<Option<u32>>,
    /// Per-variant term figures; empty when the ROI has no variants.
    pub variants: Vec<VariantDiagnostics>,
    pub verdict: SignalGateVerdict,
}

impl From<&gr_ocr::signal_mask::SignalEvaluation> for SignalDiagnostics {
    fn from(evaluation: &gr_ocr::signal_mask::SignalEvaluation) -> Self {
        use gr_ocr::signal_mask::SignalVerdict;
        Self {
            union: evaluation.union,
            excluded: evaluation.excluded,
            total: evaluation.total,
            floor: evaluation.floor,
            ceilings: evaluation.ceilings.clone(),
            variants: evaluation
                .variants
                .iter()
                .map(|variant| VariantDiagnostics {
                    terms: variant
                        .terms
                        .iter()
                        .map(|term| TermDiagnostics {
                            count: term.count,
                            floor: term.floor,
                            ceiling: term.ceiling,
                        })
                        .collect(),
                    holds: variant.holds(),
                })
                .collect(),
            verdict: match evaluation.verdict {
                SignalVerdict::Pass => SignalGateVerdict::Pass,
                SignalVerdict::BelowFloor => SignalGateVerdict::BelowFloor,
                SignalVerdict::NoVariant => SignalGateVerdict::NoVariant,
                SignalVerdict::AboveCeiling { signal } => SignalGateVerdict::AboveCeiling {
                    // A ROI cannot hold anywhere near `u32::MAX` signals.
                    signal: u32::try_from(signal).unwrap_or(u32::MAX),
                },
            },
        }
    }
}

/// Errors surfaced by the dev preview. `SessionActive` is the only one used
/// in v1 (others are kept for symmetry + future use).
#[derive(Debug, Clone, Serialize, Type)]
pub enum DevError {
    /// A real `GameSession` is running; the preview refused so it never
    /// contends for the OCR engine.
    SessionActive,
    #[allow(dead_code)] // kept for the TS surface + symmetry; no longer constructed
    PresetNotFound(PresetId),
    RoiNotFound {
        preset_id: PresetId,
        name: String,
    },
    CaptureUnavailable,
    CaptureFailed(String),
    EngineNotLoaded,
    PipelineFailed(String),
}

impl fmt::Display for DevError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DevError::SessionActive => {
                f.write_str("OCR jest zajęty. Zatrzymaj sesję, aby użyć podglądu.")
            }
            DevError::PresetNotFound(id) => write!(f, "preset `{id}` not found"),
            DevError::RoiNotFound { preset_id, name } => {
                write!(f, "preset `{preset_id}` has no ROI named `{name}`")
            }
            DevError::CaptureUnavailable => {
                f.write_str("screen capture is not available on this platform")
            }
            DevError::CaptureFailed(msg) => write!(f, "screen capture failed: {msg}"),
            DevError::EngineNotLoaded => f.write_str("OCR engine is not loaded"),
            DevError::PipelineFailed(msg) => write!(f, "OCR pipeline failed: {msg}"),
        }
    }
}

impl std::error::Error for DevError {}

/// Convert an [`OcrError`](gr_ocr::OcrError) into a [`DevError`].
pub fn map_ocr_error(e: gr_ocr::OcrError) -> DevError {
    use gr_ocr::OcrError;
    match e {
        OcrError::CaptureUnavailable => DevError::CaptureUnavailable,
        OcrError::CaptureFailed(msg) => DevError::CaptureFailed(msg),
        OcrError::EngineNotLoaded => DevError::EngineNotLoaded,
        OcrError::InferenceFailed(msg)
        | OcrError::ModelLoadFailed(msg)
        | OcrError::PipelineFailed(msg) => DevError::PipelineFailed(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_ocr::OcrError;

    #[test]
    fn map_ocr_error_preserves_capture_variants() {
        assert!(matches!(
            map_ocr_error(OcrError::CaptureUnavailable),
            DevError::CaptureUnavailable
        ));
        assert!(matches!(
            map_ocr_error(OcrError::CaptureFailed("boom".into())),
            DevError::CaptureFailed(msg) if msg == "boom"
        ));
        assert!(matches!(
            map_ocr_error(OcrError::EngineNotLoaded),
            DevError::EngineNotLoaded
        ));
    }

    #[test]
    fn map_ocr_error_collapses_the_three_pipeline_variants() {
        // InferenceFailed, ModelLoadFailed, and PipelineFailed all have
        // distinct meaning in gr_ocr but the dev preview only distinguishes
        // "the pipeline failed" from the other cases — this is the one place
        // that decision is made, so pin all three collapse the same way.
        for (source, msg) in [
            (OcrError::InferenceFailed("a".into()), "a"),
            (OcrError::ModelLoadFailed("b".into()), "b"),
            (OcrError::PipelineFailed("c".into()), "c"),
        ] {
            match map_ocr_error(source) {
                DevError::PipelineFailed(got) => assert_eq!(got, msg),
                other => panic!("expected PipelineFailed, got {other:?}"),
            }
        }
    }

    #[test]
    fn dev_error_display_messages_are_stable() {
        assert_eq!(
            DevError::SessionActive.to_string(),
            "OCR jest zajęty. Zatrzymaj sesję, aby użyć podglądu."
        );
        assert_eq!(
            DevError::CaptureUnavailable.to_string(),
            "screen capture is not available on this platform"
        );
        assert_eq!(
            DevError::CaptureFailed("disk full".into()).to_string(),
            "screen capture failed: disk full"
        );
        assert_eq!(
            DevError::EngineNotLoaded.to_string(),
            "OCR engine is not loaded"
        );
        assert_eq!(
            DevError::PipelineFailed("nan bbox".into()).to_string(),
            "OCR pipeline failed: nan bbox"
        );
        let preset_id = PresetId::new();
        assert_eq!(
            DevError::PresetNotFound(preset_id.clone()).to_string(),
            format!("preset `{preset_id}` not found")
        );
    }

    #[test]
    fn roi_not_found_display_includes_preset_and_roi_name() {
        let preset_id = PresetId::new();
        let err = DevError::RoiNotFound {
            preset_id: preset_id.clone(),
            name: "subtitle-bottom".to_owned(),
        };
        let msg = err.to_string();
        assert!(msg.contains("subtitle-bottom"));
        assert!(msg.contains(&preset_id.to_string()));
    }

    #[test]
    fn dev_error_implements_std_error() {
        // Exercises the (empty) std::error::Error impl marker so it's covered
        // as more than a compile-time assertion.
        let err: Box<dyn std::error::Error> = Box::new(DevError::EngineNotLoaded);
        assert_eq!(err.to_string(), "OCR engine is not loaded");
    }
}
