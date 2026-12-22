use super::*;

const OPENING: &str = "Otwórz szeroko bramę.";
const MIDDLE: &str = "Zaczekaj na żołnierzy.";
const TEXT: &str = "Otwórz szeroko bramę. Zaczekaj na żołnierzy. Gotowe.";

fn utterance() -> SegmentHit {
    SegmentHit {
        text: TEXT.into(),
        ..hit("utterance")
    }
}

fn tail() -> SegmentHit {
    SegmentHit {
        text: "Gotowe.".into(),
        ..hit("tail")
    }
}

fn paged(now: Instant) -> PartialProgress {
    let mut progress = PartialProgress::default();
    progress.observe(&detection(OPENING), &utterance(), now, false);
    progress.observe(&detection(MIDDLE), &utterance(), now, false);
    progress
}

#[test]
fn an_exact_final_page_follows_confirmed_forward_progress() {
    let now = Instant::now();
    let mut progress = paged(now);
    assert_eq!(
        progress.claim(&detection("Gotowe."), &tail(), now, |_| false),
        Some(SubtitleId::new("utterance"))
    );
}

#[test]
fn a_first_observation_in_the_middle_does_not_prove_page_progress() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    progress.observe(&detection(MIDDLE), &utterance(), now, false);
    assert_eq!(
        progress.claim(&detection("Gotowe."), &tail(), now, |_| false),
        None
    );
}

#[test]
fn a_fresh_opening_resets_proof_from_the_previous_appearance() {
    let now = Instant::now();
    let mut progress = paged(now);
    progress.observe(
        &detection("Otwórz szeroko bramę. Zaczekaj na żołnierzy."),
        &utterance(),
        now,
        false,
    );
    assert_eq!(
        progress.claim(&detection("Gotowe."), &tail(), now, |_| false),
        None
    );
}

#[test]
fn an_exact_final_page_cannot_jump_over_unread_words() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    progress.observe(&detection(OPENING), &utterance(), now, false);
    progress.observe(&detection("Zaczekaj"), &utterance(), now, false);
    assert_eq!(
        progress.claim(&detection("Gotowe."), &tail(), now, |_| false),
        None
    );
}

#[test]
fn a_finished_utterance_does_not_claim_an_exact_new_reply() {
    let now = Instant::now();
    let mut progress = paged(now);
    progress.observe(&detection("Gotowe."), &utterance(), now, false);
    assert_eq!(
        progress.claim(&detection("Gotowe."), &tail(), now, |_| false),
        None
    );
}

#[test]
fn an_exact_tail_cannot_use_expired_progress_or_another_roi() {
    let now = Instant::now();
    for (elapsed, roi) in [
        (ACTIVE_WINDOW + Duration::from_millis(1), None),
        (Duration::ZERO, Some("other".to_owned())),
    ] {
        let mut progress = paged(now);
        let mut detected = detection("Gotowe.");
        detected.roi_name = roi;
        assert_eq!(
            progress.claim(&detected, &tail(), now + elapsed, |_| false),
            None
        );
    }
}
