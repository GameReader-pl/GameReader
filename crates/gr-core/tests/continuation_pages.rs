//! Synthetic pack pages with shared prefixes and foreign trailing text.

use std::time::{Duration, Instant};

use gr_core::{MatchOutcome, StartsWithMatcher, SubtitleEntry, SubtitleId, SubtitlesFile};

const OPENING: &str = "Pozostań na posterunku i uważnie";
const MIDDLE: &str = "obserwuj drogę. Gdy przyjdzie posłaniec,";
const TAIL: &str = "zamknij bramę, potem wszyscy będziemy bezpieczni.";
const PREFIX: &str = "Otwórz szeroko bramę i zaczekaj na posłańca.";

fn entry(id: &str, text: impl Into<String>) -> SubtitleEntry {
    SubtitleEntry {
        id: SubtitleId::new(id),
        text: text.into(),
        texts: Default::default(),
    }
}

fn pack() -> SubtitlesFile {
    SubtitlesFile::from_entries(vec![
        entry("decoy", "Zamknij bramę!"),
        entry("paged", format!("{OPENING} {MIDDLE} {TAIL}")),
        entry(
            "complete",
            format!("{PREFIX} Potem sprawdź wiadomość i zamknij drzwi."),
        ),
        entry("prefix", PREFIX),
    ])
}

fn matched_id(outcome: &MatchOutcome) -> Option<&str> {
    match outcome {
        MatchOutcome::Match { id, .. } => Some(id.as_str()),
        _ => None,
    }
}

fn continued_id(outcome: &MatchOutcome) -> Option<&str> {
    match outcome {
        MatchOutcome::Continuation { id } => Some(id.as_str()),
        _ => None,
    }
}

#[test]
fn a_page_extending_a_shared_prefix_resolves_to_the_complete_entry() {
    let subtitles = pack();
    let now = Instant::now();
    let mut matcher = StartsWithMatcher::new(0.85);
    let first = matcher.on_text(&subtitles, &format!("{PREFIX} Potem sprawdź"), now);
    assert_eq!(matched_id(&first.outcome), Some("complete"));
    let second = matcher.on_text(
        &subtitles,
        "wiadomość i zamknij drzwi.",
        now + Duration::from_secs(3),
    );
    assert_eq!(continued_id(&second.outcome), Some("complete"));
}

#[test]
fn later_pages_continue_despite_one_or_two_foreign_trailing_tokens() {
    for suffix in ["XYZABCDE", "HUD ABCDE", "HUD.ABCDE"] {
        let subtitles = pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);
        assert_eq!(
            matched_id(&matcher.on_text(&subtitles, OPENING, now).outcome),
            Some("paged")
        );
        let middle = matcher.on_text(
            &subtitles,
            &format!("{MIDDLE} {suffix}"),
            now + Duration::from_secs(2),
        );
        assert_eq!(continued_id(&middle.outcome), Some("paged"), "{suffix}");
        let contaminated_tail = format!("{TAIL} {suffix}");
        assert_eq!(
            subtitles
                .find_starts_with_best(&contaminated_tail, 0.85)
                .map(|(_, entry)| entry.id.as_str()),
            Some("decoy"),
            "the stateless lookup must expose the false match this continuation guards"
        );
        let last = matcher.on_text(
            &subtitles,
            &format!("{TAIL} {suffix}"),
            now + Duration::from_secs(5),
        );
        assert_eq!(
            continued_id(&last.outcome),
            Some("paged"),
            "{suffix}: {:?}",
            last.outcome
        );
    }
}

#[test]
fn a_large_follow_up_sentence_is_not_absorbed_as_foreign_text() {
    let subtitles = pack();
    let now = Instant::now();
    let mut matcher = StartsWithMatcher::new(0.85);
    matcher.on_text(&subtitles, OPENING, now);
    let next = matcher.on_text(
        &subtitles,
        &format!("{TAIL} Teraz wszyscy zajmą się długą listą nowych zadań."),
        now + Duration::from_secs(5),
    );
    assert_eq!(continued_id(&next.outcome), None);
}

#[test]
fn a_complete_pack_line_with_a_short_new_ending_is_not_trimmed_into_a_continuation() {
    let next = format!("{TAIL} Już dziś!");
    let mut entries = pack().entries;
    entries.push(entry("next", &next));
    let subtitles = SubtitlesFile::from_entries(entries);
    for detection in [next.clone(), next.replace("Już dziś", "Juz dzis")] {
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);
        matcher.on_text(&subtitles, OPENING, now);
        matcher.on_text(&subtitles, TAIL, now + Duration::from_secs(3));
        let result = matcher.on_text(&subtitles, &detection, now + Duration::from_secs(5));
        assert_eq!(matched_id(&result.outcome), Some("next"), "{detection}");
    }
}
