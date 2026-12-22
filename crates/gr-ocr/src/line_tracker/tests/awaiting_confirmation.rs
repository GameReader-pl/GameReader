//! `awaiting_confirmation` is what lets the live pipeline request the
//! confirming frame of a short line early. It must be true exactly while the
//! one-frame wait is running.

use super::{cfg, runs, tracker, RoiLineTracker, THRESHOLD};
use crate::types::OcrTextLine;

fn boxed(text: &str) -> OcrTextLine {
    OcrTextLine {
        bbox: Some([100.0, 0.0, 260.0, 70.0]),
        ..OcrTextLine::new(text, 0.99)
    }
}

#[test]
fn a_fresh_short_boxed_line_awaits_confirmation_until_the_second_reading() {
    let mut t = tracker();
    assert!(runs(&t.observe(&[boxed("Jasne.")])).is_empty());
    assert!(t.awaiting_confirmation());

    assert_eq!(runs(&t.observe(&[boxed("Jasne.")])), vec![vec!["Jasne."]]);
    assert!(
        !t.awaiting_confirmation(),
        "an emitted line has nothing left to confirm"
    );
}

#[test]
fn long_lines_and_lines_without_a_box_never_await_confirmation() {
    let mut t = tracker();
    t.observe(&[boxed("To jest wystarczajaco dluga linia.")]);
    assert!(!t.awaiting_confirmation());

    let mut t = tracker();
    t.observe(&[OcrTextLine::new("Jasne.", 0.99)]);
    assert!(!t.awaiting_confirmation());
}

#[test]
fn a_short_tail_holds_its_long_companion_and_requests_confirmation() {
    let mut t = tracker();
    let first = t.observe(&[boxed("Nie wiem, czemu przyszedl, ale..."), boxed("No.")]);
    assert!(runs(&first).is_empty());
    assert!(t.awaiting_confirmation());
}

#[test]
fn a_coalescing_window_is_not_shortened_by_early_frames() {
    let mut t = RoiLineTracker::new(cfg(1, 5), THRESHOLD);
    t.observe(&[boxed("Jasne.")]);
    assert!(!t.awaiting_confirmation());
}
