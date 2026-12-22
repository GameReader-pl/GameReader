//! Per-frame "why" report for the dev preview: which gate decided the frame
//! and what happened to every line the detector found. Built only on the
//! synchronous preview path ([`crate::OcrPipeline::recognize_one_with_timings`]);
//! the live session never pays for it.

use std::cmp::Ordering;

use serde::Serialize;
use specta::Type;

use crate::line_appearance::AppearanceMiss;
use crate::line_filter::{RejectReason, RejectedLine};
use crate::settings::PipelineSettings;
use crate::types::OcrTextLine;

/// The stage that decided a frame, first match wins.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FrameVerdict {
    /// The signal mask found no subtitle colour (or a ceiling was crossed).
    SignalMask,
    /// The detector found no text in the preprocessed ROI.
    NoTextDetected,
    /// Text was detected, but the line-appearance or speaker-colour rule
    /// removed every box before recognition.
    AllCropsFiltered,
    /// Every recognised line was rejected by a per-line gate or read as blank.
    AllLinesRejected,
    /// At least one subtitle was emitted.
    Emitted { count: u32 },
    /// A new line is waiting for `stable_frames` confirmation: `seen` of
    /// `needed` consecutive frames have read it.
    AwaitingConfirmation { seen: u32, needed: u32 },
    /// The same line is still on screen and was already emitted.
    AlreadyEmitted,
    /// The emission ring held back an identical reading emitted less than
    /// `window_ms` ago.
    Duplicate { window_ms: u32 },
    /// Lines were kept but the debounce produced nothing (a replaced line
    /// retiring the previous one, or no multi-line run ready).
    NoTransition,
}

/// Why one detected line was kept or discarded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LineVerdict {
    /// Passed every per-line gate.
    Kept,
    /// Outside every enabled center-line band. `left`/`right` are the line's
    /// horizontal edges as shares of the prepared image width (`null` when
    /// detection gave no box).
    CenterLine {
        left: Option<f64>,
        right: Option<f64>,
    },
    /// Fewer characters than `min_text_length`.
    TooShort { chars: u32, min: u32 },
    /// Confidence below `confidence_threshold`.
    LowConfidence { threshold: f32 },
    /// Drawn in a speaker-name colour (`speaker_label.line_color`).
    SpeakerColor,
    /// Failed the ROI's line-appearance check; `miss` is the first condition
    /// it failed (`null` when not known).
    LineAppearance { miss: Option<AppearanceMiss> },
    /// Kept by the gates but recognised as blank.
    Unreadable,
}

/// One detected line and its verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct LineDiagnostic {
    /// The reading after speaker-label stripping.
    pub text: String,
    /// The reading before a speaker label was stripped, when one was.
    pub text_unstripped: Option<String>,
    pub confidence: f32,
    /// `[left, top, right, bottom]` in prepared-image pixels.
    pub bbox: Option<[f64; 4]>,
    pub verdict: LineVerdict,
}

/// The full account of one preview frame.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct FrameDiagnostics {
    pub verdict: FrameVerdict,
    /// Every detected line in reading order. Empty when recognition did not
    /// run or diagnostics were not requested.
    pub lines: Vec<LineDiagnostic>,
    /// The detected boxes matched the previous frame, so recognition was
    /// skipped and the previous reading was replayed into the debounce.
    pub recognition_replayed: bool,
}

impl FrameDiagnostics {
    /// A frame decided before any line was read.
    #[must_use]
    pub fn without_lines(verdict: FrameVerdict) -> Self {
        Self {
            verdict,
            lines: Vec::new(),
            recognition_replayed: false,
        }
    }
}

impl LineDiagnostic {
    /// A line a raw-capture rule removed before recognition.
    #[must_use]
    pub fn dropped_before_recognition(
        text: String,
        confidence: f32,
        bbox: [f64; 4],
        verdict: LineVerdict,
    ) -> Self {
        Self {
            text,
            text_unstripped: None,
            confidence,
            bbox: Some(bbox),
            verdict,
        }
    }

    /// A line a per-line gate rejected, with the threshold it missed.
    #[must_use]
    pub fn from_rejected(
        rejected: &RejectedLine,
        settings: &PipelineSettings,
        image_w: u32,
    ) -> Self {
        let verdict = match rejected.reason {
            RejectReason::CenterLine => {
                let width = f64::from(image_w);
                let share = |edge: f64| (width > 0.0).then(|| edge / width);
                LineVerdict::CenterLine {
                    left: rejected.bbox.and_then(|b| share(b[0])),
                    right: rejected.bbox.and_then(|b| share(b[2])),
                }
            }
            RejectReason::TooShort => LineVerdict::TooShort {
                chars: u32::try_from(rejected.text.chars().count()).unwrap_or(u32::MAX),
                min: u32::from(settings.min_text_length),
            },
            RejectReason::LowConfidence => LineVerdict::LowConfidence {
                threshold: settings.confidence_threshold,
            },
            RejectReason::SpeakerColor => LineVerdict::SpeakerColor,
            // The per-line gates never report this today; the split before
            // recognition builds its own verdict with the failed condition.
            RejectReason::LineAppearance => LineVerdict::LineAppearance { miss: None },
        };
        Self {
            text: rejected.text.clone(),
            text_unstripped: None,
            confidence: rejected.confidence,
            bbox: rejected.bbox,
            verdict,
        }
    }

    /// A line that passed every per-line gate.
    #[must_use]
    pub fn from_kept(line: &OcrTextLine) -> Self {
        let verdict = if line.text.trim().is_empty() {
            LineVerdict::Unreadable
        } else {
            LineVerdict::Kept
        };
        Self {
            text: line.text.clone(),
            text_unstripped: line.text_unstripped.clone(),
            confidence: line.confidence,
            bbox: line.bbox,
            verdict,
        }
    }
}

/// Sort diagnostics top to bottom, then left to right, like
/// [`crate::sort_reading_order`]; lines without a box go last.
pub fn sort_diagnostics(lines: &mut [LineDiagnostic]) {
    lines.sort_by(|a, b| match (a.bbox, b.bbox) {
        (Some(a), Some(b)) => a[1]
            .partial_cmp(&b[1])
            .unwrap_or(Ordering::Equal)
            .then_with(|| a[0].partial_cmp(&b[0]).unwrap_or(Ordering::Equal)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> PipelineSettings {
        let mut s = PipelineSettings::from_ocr_settings(&gr_core::OcrSettings::default());
        s.min_text_length = 3;
        s.confidence_threshold = 0.7;
        s
    }

    fn rejected(text: &str, bbox: Option<[f64; 4]>, reason: RejectReason) -> RejectedLine {
        RejectedLine {
            text: text.to_owned(),
            confidence: 0.5,
            bbox,
            reason,
        }
    }

    #[test]
    fn too_short_reports_length_and_minimum() {
        let d = LineDiagnostic::from_rejected(
            &rejected("ab", None, RejectReason::TooShort),
            &settings(),
            100,
        );
        assert_eq!(d.verdict, LineVerdict::TooShort { chars: 2, min: 3 });
    }

    #[test]
    fn low_confidence_reports_the_threshold() {
        let d = LineDiagnostic::from_rejected(
            &rejected("hello", None, RejectReason::LowConfidence),
            &settings(),
            100,
        );
        assert_eq!(d.verdict, LineVerdict::LowConfidence { threshold: 0.7 });
    }

    #[test]
    fn center_line_reports_edges_as_width_shares() {
        let d = LineDiagnostic::from_rejected(
            &rejected(
                "HUD",
                Some([10.0, 0.0, 20.0, 5.0]),
                RejectReason::CenterLine,
            ),
            &settings(),
            200,
        );
        assert_eq!(
            d.verdict,
            LineVerdict::CenterLine {
                left: Some(0.05),
                right: Some(0.1)
            }
        );
    }

    #[test]
    fn blank_kept_line_is_unreadable() {
        let d = LineDiagnostic::from_kept(&OcrTextLine::new("  ", 0.9));
        assert_eq!(d.verdict, LineVerdict::Unreadable);
        let d = LineDiagnostic::from_kept(&OcrTextLine::new("tak", 0.9));
        assert_eq!(d.verdict, LineVerdict::Kept);
    }

    #[test]
    fn sort_puts_lines_in_reading_order_and_boxless_last() {
        let line = |text: &str, bbox: Option<[f64; 4]>| LineDiagnostic {
            text: text.to_owned(),
            text_unstripped: None,
            confidence: 0.9,
            bbox,
            verdict: LineVerdict::Kept,
        };
        let mut lines = vec![
            line("none", None),
            line("bottom", Some([0.0, 20.0, 5.0, 25.0])),
            line("top-right", Some([10.0, 0.0, 15.0, 5.0])),
            line("top-left", Some([0.0, 0.0, 5.0, 5.0])),
        ];
        sort_diagnostics(&mut lines);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["top-left", "top-right", "bottom", "none"]);
    }
}
