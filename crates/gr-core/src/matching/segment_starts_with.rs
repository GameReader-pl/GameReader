use super::segment::segment_by;
use crate::subtitles_file::normalize;
use crate::{SegmentHit, SubtitlesFile};

/// Splits visual lines into complete or partially revealed pack utterances.
///
/// Unlike the joined `StartsWith` lookup, every candidate run must be accounted
/// for by its entry: a matching prefix cannot consume a second speaker's line.
/// Best score wins, with the longest run winning ties, as in [`crate::segment_lines`].
/// This probe is stateless; callers deduplicate each hit using its line lifetimes.
#[must_use]
pub fn segment_lines_starts_with(
    subtitles: &SubtitlesFile,
    lines: &[&str],
    threshold: f64,
) -> Vec<SegmentHit> {
    segment_by(lines, |candidate| {
        let (score, entry) = subtitles.find_starts_with_best(candidate, threshold)?;
        let needle: Vec<char> = normalize(candidate).chars().collect();
        let haystack: Vec<char> = normalize(&entry.text).chars().collect();
        if needle.len() >= haystack.len() {
            // Complete readings use the whole-text lookup to distinguish entries
            // differing only in punctuation. Allow OCR insertions, scoring the
            // entire run so an
            // exact shorter run beats one that includes another speaker.
            return subtitles.find_by_text_fuzzy_with_score(candidate, threshold);
        }
        let Some(alignment) = gr_rapidfuzz::fuzz::CachedPartialRatio::new(&needle)
            .containment(&haystack, threshold * 100.0)
        else {
            // Not a fragment, but possibly the complete line with diacritics or
            // spaces lost.
            return subtitles.find_by_text_fuzzy_with_score(candidate, threshold);
        };
        Some((score.min(alignment.score / 100.0), entry))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SubtitleEntry, SubtitleId};

    fn pack(texts: &[&str]) -> SubtitlesFile {
        SubtitlesFile::from_entries(
            texts
                .iter()
                .enumerate()
                .map(|(i, text)| SubtitleEntry {
                    id: SubtitleId::new(i.to_string()),
                    text: (*text).into(),
                    texts: Default::default(),
                })
                .collect(),
        )
    }

    #[test]
    fn wrapped_partial_beats_a_short_entry_sharing_its_opening() {
        let subtitles = pack(&[
            "Otwórz szeroko bramę",
            "Otwórz szeroko bramę i zaczekaj na pozostałych żołnierzy.",
        ]);
        let hits = segment_lines_starts_with(
            &subtitles,
            &["Otwórz szeroko bramę", "i zaczekaj na pozostałych"],
            0.85,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id.as_str(), "1");
        assert_eq!(hits[0].range, 0..2);
    }

    #[test]
    fn noisy_partial_and_unknown_line_do_not_hide_a_reply() {
        let subtitles = pack(&[
            "Otwórz szeroko bramę i zaczekaj na pozostałych żołnierzy.",
            "Musimy szybko wracać do domu zanim zapadnie ciemność.",
        ]);
        let hits = segment_lines_starts_with(
            &subtitles,
            &[
                "Otworz szeroko bramę",
                "xyz xyz xyz",
                "Musimy szybko wracać",
            ],
            0.85,
        );
        assert_eq!(
            hits.iter()
                .map(|h| (h.id.as_str(), h.range.clone()))
                .collect::<Vec<_>>(),
            [("0", 0..1), ("1", 2..3)]
        );
    }

    #[test]
    fn insufficient_partial_evidence_does_not_match() {
        let subtitles = pack(&["Otwórz szeroko bramę i zaczekaj na pozostałych żołnierzy."]);
        assert!(segment_lines_starts_with(&subtitles, &["Otw"], 0.85).is_empty());
    }
    #[test]
    fn complete_lines_with_identical_normalized_text_use_their_punctuation() {
        let subtitles = pack(&["Hello?", "\"Hello?\"."]);
        let hits = segment_lines_starts_with(&subtitles, &["\"Hello?\"."], 0.85);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id.as_str(), "1");
    }
}
