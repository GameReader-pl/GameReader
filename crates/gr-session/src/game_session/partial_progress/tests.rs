use super::*;

const TEXT: &str = "Otwórz szeroko bramę i zaczekaj na pozostałych żołnierzy.";

fn hit(id: &str) -> SegmentHit {
    SegmentHit {
        id: SubtitleId::new(id),
        text: TEXT.into(),
        score: 1.0,
        range: 0..1,
    }
}

fn detection(text: &str) -> DetectedSubtitle {
    DetectedSubtitle::new(text.to_owned(), 1.0)
}

#[test]
fn an_expired_utterance_does_not_absorb_a_new_fragment() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    assert!(!progress.observe(&detection("Otwórz szeroko bramę"), &hit("a"), now, false));
    assert!(!progress.observe(
        &detection("i zaczekaj na pozostałych żołnierzy"),
        &hit("a"),
        now + ACTIVE_WINDOW + Duration::from_millis(1),
        false
    ));
}

#[test]
fn rereading_the_opening_does_not_rewind_page_progress() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    let opening = detection("Otwórz szeroko bramę");
    let tail = detection("i zaczekaj na pozostałych żołnierzy");
    assert!(!progress.observe(&opening, &hit("a"), now, false));
    assert!(progress.observe(&tail, &hit("a"), now, false));
    assert!(!progress.observe(&opening, &hit("a"), now, true));
    assert!(!progress.observe(&tail, &hit("a"), now, true));
}

#[test]
fn many_utterances_keep_bounded_progress_without_evicting_recently_seen_lines() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    let opening = detection("Otwórz szeroko bramę");
    for i in 0..MAX_READINGS + 1 {
        progress.observe(
            &opening,
            &hit(&i.to_string()),
            now + Duration::from_millis(i as u64),
            false,
        );
    }
    assert_eq!(progress.readings.len(), MAX_READINGS);
    let later = now + Duration::from_secs(1);
    let tail = detection("i zaczekaj na pozostałych żołnierzy");
    assert!(progress.observe(&tail, &hit(&MAX_READINGS.to_string()), later, false));
    assert!(!progress.observe(&tail, &hit("0"), later, false));
}

mod claims;
mod exact_tail;
mod noisy_tail;
mod repeated_tail;
