use super::*;

const TEXT: &str = "Rany, to niesamowite – dziwne, ale niesamowite!";
const OPENING: &str = "Rany, to niesamowite - dziwne, ale";

fn utterance() -> SegmentHit {
    SegmentHit {
        text: TEXT.into(),
        ..hit("utterance")
    }
}

fn tail() -> SegmentHit {
    SegmentHit {
        text: "Niesamowite!".into(),
        ..hit("tail")
    }
}

#[test]
fn a_repeated_exact_tail_can_follow_its_opening_without_a_middle_page() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    progress.observe(&detection(OPENING), &utterance(), now, false);
    let range = subtitle_fragment_range("niesamowite!", TEXT, 0.85);
    let frontier = progress.readings[0].read_upto;
    assert_eq!(
        progress.claim(&detection("niesamowite!"), &tail(), now, |_| false),
        Some(SubtitleId::new("utterance")),
        "global={range:?}, frontier={frontier}"
    );
}

#[test]
fn corrected_readings_of_a_claimed_repeated_tail_keep_the_same_owner() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    progress.observe(&detection(OPENING), &utterance(), now, false);
    progress.claim(&detection("niesamowite!"), &tail(), now, |_| false);
    assert_eq!(
        progress.claim(&detection("NIESAMOWITE..."), &tail(), now, |id| id.as_str()
            == "utterance"),
        Some(SubtitleId::new("utterance"))
    );
}

#[test]
fn a_repeated_word_cannot_skip_unread_words_to_reach_the_final_page() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    let longer = SegmentHit {
        text: "Rany, to niesamowite – dziwne, ale jednak całkowicie niesamowite!".into(),
        ..utterance()
    };
    progress.observe(&detection(OPENING), &longer, now, false);
    assert_eq!(
        progress.claim(&detection("niesamowite!"), &tail(), now, |_| false),
        None
    );
}

#[test]
fn a_word_consumed_before_completion_does_not_claim_a_fresh_reply() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    progress.observe(&detection(TEXT), &utterance(), now, false);
    assert_eq!(
        progress.claim(&detection("niesamowite!"), &tail(), now, |_| false),
        None
    );
}

#[test]
fn a_repeated_word_cannot_use_another_roi_or_expired_progress() {
    let now = Instant::now();
    for (elapsed, roi) in [
        (ACTIVE_WINDOW + Duration::from_millis(1), None),
        (Duration::ZERO, Some("other".to_owned())),
    ] {
        let mut progress = PartialProgress::default();
        progress.observe(&detection(OPENING), &utterance(), now, false);
        let mut detected = detection("niesamowite!");
        detected.roi_name = roi;
        assert_eq!(
            progress.claim(&detected, &tail(), now + elapsed, |_| false),
            None
        );
    }
}

#[test]
fn a_substring_inside_a_consumed_word_is_not_proof_of_a_repeated_reply() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    let longer = SegmentHit {
        text: "Wybornie zrobione, nie.".into(),
        ..utterance()
    };
    let reply = SegmentHit {
        text: "Nie.".into(),
        ..tail()
    };
    progress.observe(&detection("Wybornie zrobione"), &longer, now, false);
    assert_eq!(
        progress.claim(&detection("Nie."), &reply, now, |_| false),
        None
    );
}
