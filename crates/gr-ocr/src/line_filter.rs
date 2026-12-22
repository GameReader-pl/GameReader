//! Per-line gates shared between the synchronous dev-preview pipeline
//! (`pipeline.rs`) and the async inference task (`inference_task.rs`). Stage 5
//! speaker-prefix strip, the center-line spatial gate, and Stage 6 length /
//! confidence gates run here so the two paths can never drift.

use std::cmp::Ordering;

mod name_line;
mod row_fragments;

use serde::Serialize;
use specta::Type;
use tracing::warn;

use gr_core::RoiPreset;

use crate::center_line_filter;
use crate::settings::PipelineSettings;
use crate::types::OcrTextLine;

/// Why a line was discarded. Surfaced to the preset editor so an author can
/// tell "my band is wrong" apart from "the text was too short".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// The line's bbox overlapped none of the ROI's enabled center-line bands.
    CenterLine,
    /// Fewer characters than `min_text_length`.
    TooShort,
    /// Below `confidence_threshold`.
    LowConfidence,
    /// Drawn in a speaker-name colour (`speaker_label.line_color`). Decided
    /// on the raw capture before recognition.
    SpeakerColor,
    /// Did not look like subtitle text (`line_appearance`: text colour,
    /// background or height). Decided on the raw capture before recognition.
    LineAppearance,
}

/// Output of [`filter_lines_by_gates`]: the lines kept for downstream pipeline
/// stages and every line a gate discarded, in the order the gates saw them (so
/// the dev preview can explain each drop without re-scanning the input).
#[derive(Debug, Clone)]
pub struct FilteredLines {
    pub kept: Vec<OcrTextLine>,
    pub rejected: Vec<RejectedLine>,
}

impl FilteredLines {
    /// The first line a gate discarded, if any.
    #[must_use]
    pub fn first_rejected(&self) -> Option<&RejectedLine> {
        self.rejected.first()
    }
}

/// One line a per-line gate discarded.
#[derive(Debug, Clone)]
pub struct RejectedLine {
    pub text: String,
    pub confidence: f32,
    /// The line's box in prepared-image pixels, when detection gave one.
    pub bbox: Option<[f64; 4]>,
    pub reason: RejectReason,
}

/// Join kept lines into one subtitle string, dropping blanks. `pick` selects
/// which reading of each line to use — `|l| l.text.as_str()` for the post-gate
/// text, `text_unstripped` when the pre-strip reading is wanted. Lives here
/// alongside the gates so `pipeline.rs` and `inference_task.rs` join the same
/// way.
pub fn join_lines(lines: &[OcrTextLine], pick: impl Fn(&OcrTextLine) -> &str) -> String {
    let mut out = String::new();
    let mut first = true;
    for line in lines {
        let trimmed = pick(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if !first {
            out.push(' ');
        }
        out.push_str(trimmed);
        first = false;
    }
    out
}

/// Sort kept lines into reading order — top to bottom, then left to right.
///
/// The detector's emission order is an implementation detail of the model and
/// carries no guarantee. **Every** path needs this, not just multi-line
/// tracking: `join_lines` concatenates in slice order, so unsorted input turns
/// the detector's raster-scan order into word order in the emitted subtitle —
/// which reads as words going missing from a sentence. Multi-line tracking needs
/// it for the further reason that run grouping and playback order are both
/// defined by what is above what on screen.
///
/// This was once called only when `roi.multi_line.is_some()`. Both benchmarks
/// (`engine_bench::joined`, `benchmark::join_recognized`) sort before scoring
/// CER, so the accuracy numbers recorded in `gr-ocr-engine/AGENTS.md` and
/// `kpi/baseline.json` were all measured through a sorted join that the joined
/// production path did not perform. Keep the two in step.
///
/// Lines the detector gave no bbox cannot be placed, so they keep their relative
/// order and sort last rather than being dropped.
pub fn sort_reading_order(lines: &mut [OcrTextLine]) {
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

/// Apply production-pipeline gates: spatial filtering, horizontal-fragment
/// assembly, speaker-label rules (inline prefixes, then a name on its own top
/// line), then length and confidence checks.
/// Shared by the live provider and dev preview.
///
/// `image_w` is the width of the **preprocessed image the detector ran on**,
/// which is the coordinate space of every line's `bbox` — see
/// `center_line_filter::keep`. It is only read when the ROI
/// configures a center-line filter.
pub fn filter_lines_by_gates(
    mut lines: Vec<OcrTextLine>,
    settings: &PipelineSettings,
    roi: &RoiPreset,
    image_w: u32,
) -> FilteredLines {
    let min_len = settings.min_text_length as usize;
    let conf = settings.confidence_threshold;

    // Apply the spatial gate before grouping so HUD text cannot join a subtitle.
    let mut rejected: Vec<RejectedLine> = Vec::new();
    let mut reject = |line: &OcrTextLine, reason: RejectReason| {
        rejected.push(RejectedLine {
            text: line.text.clone(),
            confidence: line.confidence,
            bbox: line.bbox,
            reason,
        });
        false
    };
    // Lines the spatial gate had to wave through because detection gave them
    // no box to place. Counted per frame, warned once — never per line.
    let mut unplaceable = 0usize;
    lines.retain(|line| {
        if let Some(filter) = &roi.center_line_filter {
            if filter.is_active() && line.bbox.is_none() {
                unplaceable += 1;
            }
            if !center_line_filter::keep(line.bbox, filter, f64::from(image_w)) {
                return reject(line, RejectReason::CenterLine);
            }
        }
        true
    });

    row_fragments::merge(&mut lines);

    if let Some(rules) = roi.speaker_label_rules() {
        for line in &mut lines {
            if let Some(stripped) = rules.strip_prefix(&line.text) {
                let stripped = stripped.to_owned();
                // Keep the pre-strip reading: a text rule cannot distinguish
                // a speaker label from a short opening clause, and only the
                // pack can settle it (`gr_core::resolve_speaker_strip`).
                line.text_unstripped = Some(std::mem::replace(&mut line.text, stripped));
            }
        }
        if rules.name_line() {
            name_line::fold_into_next(&mut lines, &rules);
        }
    }

    lines.retain(|line| {
        if line.text.chars().count() < min_len {
            return reject(line, RejectReason::TooShort);
        }
        if line.confidence < conf {
            return reject(line, RejectReason::LowConfidence);
        }
        true
    });

    if unplaceable > 0 {
        warn!(
            roi = %roi.name,
            lines = unplaceable,
            "center-line filter active but these lines had no bbox — kept unfiltered"
        );
    }

    FilteredLines {
        kept: lines,
        rejected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{CenterLineBand, CenterLineFilter, RoiGeometry, RoiRect};

    fn settings() -> PipelineSettings {
        let mut s = PipelineSettings::from_ocr_settings(&gr_core::OcrSettings::default());
        s.min_text_length = 3;
        s.confidence_threshold = 0.5;
        s
    }

    fn roi() -> RoiPreset {
        RoiPreset {
            name: "subtitle-bottom".to_owned(),
            rect: RoiRect {
                x: 0.0,
                y: 0.7,
                width: 1.0,
                height: 0.3,
            },
            geometry: RoiGeometry::default(),
            preprocessing: Vec::new(),
            signal_detection: None,
            center_line_filter: None,
            line_appearance: None,
            strip_speaker_prefix: false,
            multi_line: None,
            speaker_label: None,
        }
    }

    /// A line at `[left, right]` horizontally, comfortably long and confident
    /// so only the gate under test can reject it.
    fn line(text: &str, confidence: f32, left: f64, right: f64) -> OcrTextLine {
        OcrTextLine {
            text: text.to_owned(),
            text_unstripped: None,
            confidence,
            bbox: Some([left, 0.0, right, 10.0]),
        }
    }

    fn centered_roi() -> RoiPreset {
        RoiPreset {
            // band [25, 75] over a 100px image
            center_line_filter: Some(CenterLineFilter {
                bands: vec![CenterLineBand::centered(0.5)],
            }),
            ..roi()
        }
    }

    fn texts(f: &FilteredLines) -> Vec<&str> {
        f.kept.iter().map(|l| l.text.as_str()).collect()
    }

    /// A line placed at `[top, bottom]` vertically; horizontal span is fixed
    /// and comfortably inside any band.
    fn placed(text: &str, top: f64, left: f64) -> OcrTextLine {
        OcrTextLine {
            text: text.to_owned(),
            text_unstripped: None,
            confidence: 0.9,
            bbox: Some([left, top, left + 20.0, top + 10.0]),
        }
    }

    fn order(lines: &[OcrTextLine]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn sort_reading_order_sorts_top_to_bottom() {
        let mut lines = vec![placed("dolna", 40.0, 0.0), placed("gorna", 10.0, 0.0)];
        sort_reading_order(&mut lines);
        assert_eq!(order(&lines), ["gorna", "dolna"]);
    }

    #[test]
    fn sort_reading_order_breaks_ties_left_to_right() {
        let mut lines = vec![placed("prawa", 10.0, 50.0), placed("lewa", 10.0, 5.0)];
        sort_reading_order(&mut lines);
        assert_eq!(order(&lines), ["lewa", "prawa"]);
    }

    #[test]
    fn sort_reading_order_puts_unplaceable_lines_last() {
        // No bbox means no position; keep them rather than lose the text.
        let mut lines = vec![
            OcrTextLine::new("bez ramki", 0.9),
            placed("dolna", 40.0, 0.0),
            placed("gorna", 10.0, 0.0),
        ];
        sort_reading_order(&mut lines);
        assert_eq!(order(&lines), ["gorna", "dolna", "bez ramki"]);
    }

    #[test]
    fn sort_reading_order_is_stable_for_equal_positions() {
        let mut lines = vec![placed("pierwsza", 10.0, 0.0), placed("druga", 10.0, 0.0)];
        sort_reading_order(&mut lines);
        assert_eq!(order(&lines), ["pierwsza", "druga"]);
    }

    #[test]
    fn the_joined_path_reads_in_reading_order_not_detector_order() {
        // `join_lines` concatenates in slice order, so an unsorted `kept` turns
        // the detector's raster emission order into word order in the emitted
        // subtitle. This is the round trip production performs on a ROI with no
        // `multi_line` config — gates, then sort, then join — and it used to
        // skip the sort.
        assert!(roi().multi_line.is_none(), "this is the joined path");
        let lines = vec![
            placed("kawalku, zrozumiano?", 40.0, 0.0),
            placed("Wez limuzyne, ale przyprowadz ja", 10.0, 0.0),
        ];
        let mut kept = filter_lines_by_gates(lines, &settings(), &roi(), 100).kept;
        sort_reading_order(&mut kept);
        assert_eq!(
            join_lines(&kept, |l| l.text.as_str()),
            "Wez limuzyne, ale przyprowadz ja kawalku, zrozumiano?"
        );
    }

    #[test]
    fn length_gate_drops_short_lines() {
        let lines = vec![
            line("ok", 0.9, 30.0, 60.0),
            line("long enough", 0.9, 30.0, 60.0),
        ];
        let out = filter_lines_by_gates(lines, &settings(), &roi(), 100);
        assert_eq!(texts(&out), ["long enough"]);
        let rej = out.first_rejected().cloned().expect("short line reported");
        assert_eq!(rej.reason, RejectReason::TooShort);
        assert_eq!(rej.text, "ok");
    }

    #[test]
    fn confidence_gate_drops_unsure_lines() {
        let lines = vec![
            line("unsure", 0.1, 30.0, 60.0),
            line("sure", 0.9, 30.0, 60.0),
        ];
        let out = filter_lines_by_gates(lines, &settings(), &roi(), 100);
        assert_eq!(texts(&out), ["sure"]);
        let rej = out
            .first_rejected()
            .cloned()
            .expect("low-confidence line reported");
        assert_eq!(rej.reason, RejectReason::LowConfidence);
        assert!((rej.confidence - 0.1).abs() < f32::EPSILON);
    }

    #[test]
    fn speaker_prefix_is_stripped_only_when_the_roi_opts_in() {
        let lines = vec![line("Arthur: hello there", 0.9, 30.0, 60.0)];
        let out = filter_lines_by_gates(lines.clone(), &settings(), &roi(), 100);
        assert_eq!(texts(&out), ["Arthur: hello there"]);

        let opted_in = RoiPreset {
            strip_speaker_prefix: true,
            ..roi()
        };
        let out = filter_lines_by_gates(lines, &settings(), &opted_in, 100);
        assert_eq!(texts(&out), ["hello there"]);
    }

    #[test]
    fn stripping_preserves_the_pre_strip_reading_for_the_session_to_arbitrate() {
        let opted_in = RoiPreset {
            strip_speaker_prefix: true,
            ..roi()
        };
        let out = filter_lines_by_gates(
            vec![line("Arthur: hello there", 0.9, 30.0, 60.0)],
            &settings(),
            &opted_in,
            100,
        );
        assert_eq!(out.kept[0].text, "hello there");
        assert_eq!(
            out.kept[0].text_unstripped.as_deref(),
            Some("Arthur: hello there"),
            "the session needs both readings to check them against the pack"
        );
    }

    #[test]
    fn legacy_roi_never_strips_brackets() {
        let legacy = RoiPreset {
            strip_speaker_prefix: true,
            ..roi()
        };
        let out = filter_lines_by_gates(
            vec![line("[Gorman] Długo zastanawiałem się", 0.9, 30.0, 60.0)],
            &settings(),
            &legacy,
            100,
        );
        assert_eq!(texts(&out), ["[Gorman] Długo zastanawiałem się"]);
    }

    #[test]
    fn bracket_speaker_label_strips_brackets_and_keeps_the_original() {
        let labelled = RoiPreset {
            speaker_label: Some(gr_core::SpeakerLabel {
                patterns: vec![gr_core::SpeakerLabelPattern::BracketPrefix],
                ..gr_core::SpeakerLabel::default()
            }),
            ..roi()
        };
        let out = filter_lines_by_gates(
            vec![line("[Oonagh] O taaa...? Ten, który", 0.9, 30.0, 60.0)],
            &settings(),
            &labelled,
            100,
        );
        assert_eq!(texts(&out), ["O taaa...? Ten, który"]);
        assert_eq!(
            out.kept[0].text_unstripped.as_deref(),
            Some("[Oonagh] O taaa...? Ten, który")
        );
    }

    #[test]
    fn name_line_is_folded_before_the_length_gate() {
        // "Ai" alone would fail min_text_length = 3. The fold runs first, so
        // the name still reaches the session's pre-strip reading instead of
        // being reported as a short line.
        let labelled = RoiPreset {
            speaker_label: Some(gr_core::SpeakerLabel {
                patterns: vec![gr_core::SpeakerLabelPattern::NameLine],
                custom_patterns: Vec::new(),
                line_color: None,
            }),
            ..roi()
        };
        let lines = vec![
            placed("Ai", 0.0, 0.0),
            placed("Our boss gives us impossible tasks", 20.0, 0.0),
        ];
        let out = filter_lines_by_gates(lines, &settings(), &labelled, 100);
        assert!(out.rejected.is_empty(), "the name is not a gate rejection");
        assert_eq!(texts(&out), ["Our boss gives us impossible tasks"]);
        assert_eq!(
            out.kept[0].text_unstripped.as_deref(),
            Some("Ai Our boss gives us impossible tasks")
        );
    }

    #[test]
    fn unstripped_reading_is_absent_when_no_strip_fired() {
        // Nothing to arbitrate ⇒ nothing carried, so the session pays no cost
        // on the overwhelmingly common path.
        let out = filter_lines_by_gates(
            vec![line("plain subtitle", 0.9, 30.0, 60.0)],
            &settings(),
            &roi(),
            100,
        );
        assert!(out.kept[0].text_unstripped.is_none());
    }

    #[test]
    fn center_line_gate_drops_off_band_lines() {
        let lines = vec![
            line("centered subtitle", 0.9, 30.0, 60.0),
            line("corner hud text", 0.9, 0.0, 10.0),
        ];
        let out = filter_lines_by_gates(lines, &settings(), &centered_roi(), 100);
        assert_eq!(texts(&out), ["centered subtitle"]);
        let rej = out
            .first_rejected()
            .cloned()
            .expect("off-band line reported");
        assert_eq!(rej.reason, RejectReason::CenterLine);
        assert_eq!(rej.text, "corner hud text");
    }

    #[test]
    fn center_line_gate_runs_after_the_speaker_prefix_strip() {
        // The strip mutates text before any gate reads it.
        let opted_in = RoiPreset {
            strip_speaker_prefix: true,
            ..centered_roi()
        };
        let lines = vec![line("Arthur: hello there", 0.9, 30.0, 60.0)];
        let out = filter_lines_by_gates(lines, &settings(), &opted_in, 100);
        assert_eq!(texts(&out), ["hello there"]);
    }

    #[test]
    fn center_line_reason_wins_when_a_line_fails_several_gates() {
        // "ab" is both off-band and shorter than min_text_length; the gate
        // order (spatial first) decides what gets reported.
        let lines = vec![line("ab", 0.1, 0.0, 10.0)];
        let out = filter_lines_by_gates(lines, &settings(), &centered_roi(), 100);
        assert!(out.kept.is_empty());
        assert_eq!(out.rejected[0].reason, RejectReason::CenterLine);
    }

    #[test]
    fn inactive_filter_produces_no_spatial_rejections() {
        // Same corner line as above, but the ROI configures no bands.
        let lines = vec![line("corner hud text", 0.9, 0.0, 10.0)];
        let out = filter_lines_by_gates(lines, &settings(), &roi(), 100);
        assert_eq!(texts(&out), ["corner hud text"]);
        assert!(out.rejected.is_empty());
    }

    #[test]
    fn a_line_without_a_bbox_survives_an_active_filter() {
        let mut l = line("no bbox", 0.9, 0.0, 0.0);
        l.bbox = None;
        let out = filter_lines_by_gates(vec![l], &settings(), &centered_roi(), 100);
        assert_eq!(texts(&out), ["no bbox"]);
    }

    #[test]
    fn scaling_the_prepared_image_does_not_change_the_kept_set() {
        // The contract that makes `image_w` correct: a ROI whose pipeline
        // upscales 2x reports doubled bboxes *and* a doubled width.
        let at_100 = filter_lines_by_gates(
            vec![
                line("centered", 0.9, 30.0, 60.0),
                line("corner", 0.9, 0.0, 10.0),
            ],
            &settings(),
            &centered_roi(),
            100,
        );
        let at_200 = filter_lines_by_gates(
            vec![
                line("centered", 0.9, 60.0, 120.0),
                line("corner", 0.9, 0.0, 20.0),
            ],
            &settings(),
            &centered_roi(),
            200,
        );
        assert_eq!(texts(&at_100), ["centered"]);
        assert_eq!(texts(&at_100), texts(&at_200));
    }
}
