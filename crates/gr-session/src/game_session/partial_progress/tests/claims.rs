use super::*;

fn other(id: &str, text: &str) -> SegmentHit {
    SegmentHit {
        id: SubtitleId::new(id),
        text: text.into(),
        score: 1.0,
        range: 0..1,
    }
}

#[test]
fn a_playing_utterance_claims_a_fragment_the_pack_resolved_elsewhere() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(&detection("Otwórz szeroko bramę"), &hit("a"), now, false);
    let tail = detection("i zaczekaj na pozostałych żołnierzy");
    let longer = other(
        "c",
        "Cokolwiek innego. I zaczekaj na pozostałych żołnierzy. Jeszcze coś dalej i dalej.",
    );
    assert_eq!(
        progress.claim(&tail, &longer, now, |_| false),
        Some(SubtitleId::new("a"))
    );
}

#[test]
fn a_fragment_that_is_the_whole_resolved_entry_is_not_claimed() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(&detection("Otwórz szeroko bramę"), &hit("a"), now, false);
    let tail = detection("i zaczekaj na pozostałych żołnierzy");
    let whole = other("b", "I zaczekaj na pozostałych żołnierzy.");
    assert_eq!(progress.claim(&tail, &whole, now, |_| false), None);
}

#[test]
fn a_short_fragment_far_from_the_reading_position_is_not_claimed() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(&detection("Otwórz szeroko bramę"), &hit("a"), now, false);
    // "żołnierzy" sits at the very end, well past the frontier's slack.
    let word = detection("żołnierzy.");
    let longer = other(
        "c",
        "Żołnierzy było wielu i żaden z nich nie wrócił do domu tego dnia.",
    );
    assert_eq!(progress.claim(&word, &longer, now, |_| false), None);
}

#[test]
fn claims_do_not_cross_rois_or_outlive_the_active_window() {
    let now = Instant::now();
    let mut progress = PartialProgress::default();
    let mut opening = detection("Otwórz szeroko bramę");
    opening.roi_name = Some("captions".into());
    progress.observe(&opening, &hit("a"), now, false);
    let decoy = other(
        "c",
        "Jeszcze poczekaj. I zaczekaj na pozostałych żołnierzy.",
    );
    let mut tail = detection("i zaczekaj na pozostałych żołnierzy");
    tail.roi_name = Some("other".into());
    assert_eq!(progress.claim(&tail, &decoy, now, |_| false), None);
    tail.roi_name = opening.roi_name;
    assert_eq!(
        progress.claim(
            &tail,
            &decoy,
            now + ACTIVE_WINDOW + Duration::from_millis(1),
            |_| false
        ),
        None
    );
}

#[test]
fn a_fresh_lifetime_cannot_claim_a_page_behind_the_reading_cursor() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    let opening = detection("Otwórz szeroko bramę");
    progress.observe(&opening, &hit("a"), now, false);
    progress.observe(
        &detection("i zaczekaj na pozostałych żołnierzy"),
        &hit("a"),
        now,
        false,
    );
    let decoy = other("c", "Otwórz szeroko bramę i odejdź natychmiast.");
    assert_eq!(progress.claim(&opening, &decoy, now, |_| false), None);
}

#[test]
fn the_resolved_entries_own_progress_and_lifetimes_keep_priority() {
    for known_lifetime in [false, true] {
        let mut progress = PartialProgress::default();
        let now = Instant::now();
        let decoy = other(
            "c",
            "Zrób to teraz. I zaczekaj na pozostałych żołnierzy. Wracaj.",
        );
        let opening = if known_lifetime {
            "Wracaj."
        } else {
            "Zrób to teraz."
        };
        progress.observe(&detection(opening), &decoy, now, false);
        progress.observe(&detection("Otwórz szeroko bramę"), &hit("a"), now, false);
        let tail = detection("i zaczekaj na pozostałych żołnierzy");
        assert_eq!(
            progress.claim(&tail, &decoy, now, |id| known_lifetime && id == &decoy.id),
            None
        );
    }
}
