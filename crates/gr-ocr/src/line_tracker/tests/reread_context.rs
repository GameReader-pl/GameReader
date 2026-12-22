use super::*;

const TOP: &str = "I...? Dalej nic? Artem, słyszę tylko tykanie licznika";
const NOISY: &str = "I...? Dalej nic? Artem, słysze tylko tykanie licznika";
const TAIL: &str = "Geigera.";

#[test]
fn changed_reading_keeps_the_visible_tail_of_the_original_run() {
    let mut tracker = tracker();
    let first = tracker.observe(&frame(&[TOP, TAIL]));
    for top in [NOISY, TOP, NOISY] {
        let emitted = tracker.observe(&frame(&[top, TAIL]));
        assert_eq!(runs(&emitted), [[top, TAIL]]);
        assert!(!emitted[0].first_reading);
        for index in 0..2 {
            assert!(Arc::ptr_eq(
                &first[0].line_lifetimes[index],
                &emitted[0].line_lifetimes[index],
            ));
        }
        assert!(tracker.observe(&frame(&[top, TAIL])).is_empty());
    }
}

#[test]
fn context_does_not_invent_a_line_missing_from_the_current_frame() {
    let mut tracker = tracker();
    tracker.observe(&frame(&[TOP, TAIL]));
    assert_eq!(runs(&tracker.observe(&frame(&[NOISY]))), [[NOISY]]);
    // A returning companion keeps its group through the missing-frame grace.
    assert_eq!(runs(&tracker.observe(&frame(&[TOP, TAIL]))), [[TOP, TAIL]]);
}

#[test]
fn unchanged_context_does_not_skip_the_changed_lines_coalesce_window() {
    let mut tracker = RoiLineTracker::new(cfg(1, 5), THRESHOLD);
    tracker.observe(&frame(&[TOP, TAIL]));
    tracker.observe(&frame(&[TOP, TAIL]));
    assert!(tracker.observe(&frame(&[NOISY, TAIL])).is_empty());
    assert_eq!(
        runs(&tracker.observe(&frame(&[NOISY, TAIL]))),
        [[NOISY, TAIL]]
    );
}

#[test]
fn a_later_separate_speaker_is_not_added_to_the_old_runs_context() {
    let mut tracker = tracker();
    tracker.observe(&frame(&[TOP, TAIL]));
    assert_eq!(runs(&tracker.observe(&frame(&[TOP, TAIL, B]))), [[B]]);
    assert_eq!(
        runs(&tracker.observe(&frame(&[NOISY, TAIL, B]))),
        [[NOISY, TAIL]]
    );
}
