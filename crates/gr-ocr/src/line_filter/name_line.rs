//! Separate-name-line rule: a speaker name printed on its own line above the
//! dialogue (`EDWARD KENWAY`, `Diana`).

use gr_core::SpeakerLabelRules;
use tracing::trace;

use crate::types::OcrTextLine;

/// Height difference, relative to the dialogue line, that marks a label set in
/// a different size.
const HEIGHT_RATIO_EVIDENCE: f64 = 0.15;
/// Gap below the top line, relative to the dialogue line's height, that marks
/// it as set apart from the text below.
const GAP_RATIO_EVIDENCE: f64 = 0.6;

/// Removes the top line when it reads as a speaker name and folds it into the
/// next line's pre-strip reading.
///
/// The name is not discarded: the line below carries `name + its text` as
/// `text_unstripped`, so the joined subtitle still has a reading *with* the
/// name and the session can restore it when the pack matches that better
/// (`gr_core::resolve_speaker_strip`). Multi-line tracking carries the same
/// field per line, so both debounce modes get the arbitration.
///
/// `lines` must already be in reading order.
pub(super) fn fold_into_next(lines: &mut Vec<OcrTextLine>, rules: &SpeakerLabelRules<'_>) {
    let [top, next, ..] = lines.as_slice() else {
        return;
    };
    if top.text_unstripped.is_some() || !below(top, next) {
        return;
    }
    let evidence = layout_evidence(top.bbox, next.bbox);
    if !rules.is_name_line(&top.text, &next.text, evidence) {
        return;
    }
    let name = lines.remove(0);
    let next = &mut lines[0];
    let unstripped = format!(
        "{} {}",
        name.text.trim(),
        next.text_unstripped.as_deref().unwrap_or(&next.text).trim()
    );
    // TRACE: fires per recognized frame while a named subtitle is on screen.
    trace!(name = %name.text.trim(), evidence, "speaker name line removed");
    next.text_unstripped = Some(unstripped);
}

/// Whether `next` sits on a lower row than `top`. Lines without boxes are
/// trusted to be in reading order already.
fn below(top: &OcrTextLine, next: &OcrTextLine) -> bool {
    match (top.bbox, next.bbox) {
        (Some(a), Some(b)) => {
            let a_height = a[3] - a[1];
            b[1] >= a[1] + 0.5 * a_height
        }
        _ => true,
    }
}

/// Whether the two boxes show the top line set apart from the dialogue: a
/// different text height, or a gap wider than dialogue line spacing.
fn layout_evidence(top: Option<[f64; 4]>, next: Option<[f64; 4]>) -> bool {
    let (Some(a), Some(b)) = (top, next) else {
        return false;
    };
    let a_height = a[3] - a[1];
    let b_height = b[3] - b[1];
    if a_height <= 0.0 || b_height <= 0.0 {
        return false;
    }
    let height_differs = (a_height - b_height).abs() / b_height > HEIGHT_RATIO_EVIDENCE;
    let wide_gap = b[1] - a[3] > GAP_RATIO_EVIDENCE * b_height;
    height_differs || wide_gap
}

#[cfg(test)]
mod tests {
    use gr_core::{SpeakerLabel, SpeakerLabelPattern, SpeakerLabelRules};

    use super::fold_into_next;
    use crate::types::OcrTextLine;

    fn line(text: &str, top: f64, height: f64) -> OcrTextLine {
        let mut line = OcrTextLine::new(text, 0.95);
        line.bbox = Some([10.0, top, 400.0, top + height]);
        line
    }

    fn name_line_label() -> SpeakerLabel {
        SpeakerLabel {
            patterns: vec![SpeakerLabelPattern::NameLine],
            custom_patterns: Vec::new(),
            line_color: None,
        }
    }

    #[test]
    fn folds_a_caps_name_into_the_dialogue_below() {
        let label = name_line_label();
        let rules = SpeakerLabelRules::from_label(&label);
        let mut lines = vec![
            line("EDWARD KENWAY", 0.0, 30.0),
            line("Oczywiście, że tak. Złodziejaszek", 45.0, 40.0),
            line("nie stawiał oporu.", 95.0, 40.0),
        ];
        fold_into_next(&mut lines, &rules);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Oczywiście, że tak. Złodziejaszek");
        assert_eq!(
            lines[0].text_unstripped.as_deref(),
            Some("EDWARD KENWAY Oczywiście, że tak. Złodziejaszek")
        );
        assert!(lines[1].text_unstripped.is_none());
    }

    #[test]
    fn leaves_wrapped_dialogue_alone() {
        let label = name_line_label();
        let rules = SpeakerLabelRules::from_label(&label);
        let mut lines = vec![
            line("możemy chyba uznać ten dzień", 0.0, 40.0),
            line("za dość fortunny, prawda?", 50.0, 40.0),
        ];
        let before = lines.clone();
        fold_into_next(&mut lines, &rules);
        assert_eq!(lines, before);
    }

    #[test]
    fn needs_a_line_below() {
        let label = name_line_label();
        let rules = SpeakerLabelRules::from_label(&label);
        let mut lines = vec![line("Diana", 0.0, 30.0)];
        fold_into_next(&mut lines, &rules);
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn off_unless_enabled() {
        let rules = SpeakerLabelRules::legacy_colon();
        let mut lines = vec![line("Diana", 0.0, 30.0), line("He, he, he...", 45.0, 30.0)];
        fold_into_next(&mut lines, &rules);
        assert_eq!(lines.len(), 2);
    }
}
