//! Pack-arbitrated segmentation of a multi-line detection.
//!
//! An OCR region can show several visual lines at once. Two stacked lines are
//! either **one** utterance the game word-wrapped, or **two** utterances from
//! different speakers — and nothing about the pixels distinguishes the two
//! cases reliably across games. The voice pack does know: it is the list of
//! lines the game can actually say.
//!
//! So the split is decided by asking the pack, not by punctuation rules or
//! pixel gaps. That keeps the behaviour game- and language-independent.

use std::ops::Range;

use crate::{SubtitleEntry, SubtitleId, SubtitlesFile};

/// One resolved run of consecutive detected lines.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentHit {
    /// Stable id of the matched pack entry.
    pub id: SubtitleId,
    /// Text of the matched entry (authoritative, pack-side).
    pub text: String,
    /// Winning similarity score, `0.0..=1.0`.
    pub score: f64,
    /// Half-open range of input line indices this hit consumed.
    pub range: Range<usize>,
}

/// Greedy left-to-right segmentation of `lines` against the pack.
///
/// At each position it scores **every** contiguous run starting there and keeps
/// the best-scoring one, with the longer run winning ties. Both halves of that
/// rule are load-bearing:
///
/// - *Longest wins ties* is what makes a word-wrapped subtitle resolve to the
///   single entry that spells it, rather than to whichever half also happens to
///   be a pack line in its own right (both score 1.0).
/// - *Best score first* is what stops an over-long run from swallowing the line
///   after it: a fuzzy threshold tolerant enough for OCR noise is also tolerant
///   enough for one surplus line on a long entry, so run length alone would
///   pick a 0.86 three-line match over the exact two-line one.
///
/// Lines that no run can account for are skipped and simply absent from the
/// output — the caller reports them.
///
/// Stateless by design: it probes with [`SubtitlesFile::find_by_text_fuzzy_with_score`]
/// rather than through a [`crate::Matcher`], because speculatively feeding
/// candidate joins to a stateful matcher would corrupt `StartsWith`'s active
/// window and `Typewriter`'s FSM.
///
/// Worst case is `O(n²)` pack scans for `n` lines, but `n` is the number of
/// subtitle lines visible in one region (2–4 in practice) and this only ever
/// runs after the whole joined detection already matched nothing.
#[must_use]
pub fn segment_lines(subtitles: &SubtitlesFile, lines: &[&str], threshold: f64) -> Vec<SegmentHit> {
    segment_by(lines, |candidate| {
        subtitles.find_by_text_fuzzy_with_score(candidate, threshold)
    })
}

pub(super) fn segment_by<'a>(
    lines: &[&str],
    probe: impl Fn(&str) -> Option<(f64, &'a SubtitleEntry)>,
) -> Vec<SegmentHit> {
    let mut hits = Vec::new();
    let mut start = 0usize;
    while start < lines.len() {
        if lines[start].trim().is_empty() {
            start += 1;
            continue;
        }
        // Longest run last, so an equal score replaces the shorter candidate
        // and ties resolve to the longest run.
        let mut best: Option<SegmentHit> = None;
        for end in start + 1..=lines.len() {
            let candidate = join(&lines[start..end]);
            let Some((score, entry)) = probe(&candidate) else {
                continue;
            };
            if best.as_ref().is_none_or(|b| score >= b.score) {
                best = Some(SegmentHit {
                    id: entry.id.clone(),
                    text: entry.text.clone(),
                    score,
                    range: start..end,
                });
            }
        }
        match best {
            Some(hit) => {
                start = hit.range.end;
                hits.push(hit);
            }
            // Nothing starting here is in the pack. Drop this line and retry
            // from the next one, so one unreadable line cannot hide the
            // readable ones after it.
            None => start += 1,
        }
    }
    hits
}

/// Join a run of detected lines the same way the OCR provider joins them, so a
/// candidate probed here is character-identical to the text the whole-detection
/// match already tried.
fn join(lines: &[&str]) -> String {
    let mut out = String::new();
    for line in lines.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SubtitleEntry, SubtitleId};

    const THRESHOLD: f64 = 0.85;

    fn pack(texts: &[&str]) -> SubtitlesFile {
        SubtitlesFile::from_entries(
            texts
                .iter()
                .enumerate()
                .map(|(i, t)| SubtitleEntry {
                    id: SubtitleId::new(format!("subtitle_{i:06}")),
                    text: (*t).to_owned(),
                    texts: Default::default(),
                })
                .collect(),
        )
    }

    fn ranges(hits: &[SegmentHit]) -> Vec<Range<usize>> {
        hits.iter().map(|h| h.range.clone()).collect()
    }

    fn texts(hits: &[SegmentHit]) -> Vec<&str> {
        hits.iter().map(|h| h.text.as_str()).collect()
    }

    #[test]
    fn single_line_returns_one_hit() {
        let subs = pack(&["Wszystko w porządku?"]);
        let hits = segment_lines(&subs, &["Wszystko w porządku?"], THRESHOLD);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].range, 0..1);
        assert_eq!(texts(&hits), ["Wszystko w porządku?"]);
    }

    #[test]
    fn empty_input_returns_no_hits() {
        let subs = pack(&["cokolwiek"]);
        assert!(segment_lines(&subs, &[], THRESHOLD).is_empty());
    }

    #[test]
    fn nothing_in_the_pack_returns_empty() {
        let subs = pack(&["zupełnie co innego"]);
        let hits = segment_lines(&subs, &["pierwsza linia", "druga linia"], THRESHOLD);
        assert!(hits.is_empty());
    }

    #[test]
    fn whole_run_match_beats_a_split() {
        // The word-wrap guarantee: the pack stores the wrapped line as ONE
        // entry, so both halves must resolve to it as a single hit — even
        // though the first half alone also happens to be a pack line.
        let subs = pack(&[
            "Nie wiem, co się stało tamtej nocy, ale na pewno nie byłem tam sam.",
            "Nie wiem, co się stało tamtej nocy, ale",
        ]);
        let hits = segment_lines(
            &subs,
            &[
                "Nie wiem, co się stało tamtej nocy, ale",
                "na pewno nie byłem tam sam.",
            ],
            THRESHOLD,
        );
        assert_eq!(hits.len(), 1, "the wrapped pair must resolve as one hit");
        assert_eq!(hits[0].range, 0..2);
        assert_eq!(
            texts(&hits),
            ["Nie wiem, co się stało tamtej nocy, ale na pewno nie byłem tam sam."]
        );
    }

    #[test]
    fn two_distinct_lines_split_into_two_hits() {
        // The screenshot case: two speakers, two pack entries, two clips.
        let subs = pack(&[
            "Proszę, no! Proszę, niech ktoś okaże hojność.",
            "Wszystko w porządku?",
        ]);
        let hits = segment_lines(
            &subs,
            &[
                "Proszę, no! Proszę, niech ktoś okaże hojność.",
                "Wszystko w porządku?",
            ],
            THRESHOLD,
        );
        assert_eq!(ranges(&hits), [0..1, 1..2]);
        assert_eq!(
            texts(&hits),
            [
                "Proszę, no! Proszę, niech ktoś okaże hojność.",
                "Wszystko w porządku?"
            ]
        );
    }

    #[test]
    fn hits_are_returned_in_reading_order() {
        let subs = pack(&["druga kwestia mówcy", "pierwsza kwestia mówcy"]);
        let hits = segment_lines(
            &subs,
            &["pierwsza kwestia mówcy", "druga kwestia mówcy"],
            THRESHOLD,
        );
        assert_eq!(
            texts(&hits),
            ["pierwsza kwestia mówcy", "druga kwestia mówcy"]
        );
    }

    #[test]
    fn unknown_line_between_two_known_ones_is_skipped() {
        let subs = pack(&["pierwsza kwestia mówcy", "trzecia kwestia mówcy"]);
        let hits = segment_lines(
            &subs,
            &[
                "pierwsza kwestia mówcy",
                "napis interfejsu gry",
                "trzecia kwestia mówcy",
            ],
            THRESHOLD,
        );
        assert_eq!(ranges(&hits), [0..1, 2..3]);
    }

    #[test]
    fn three_lines_where_the_last_two_are_one_entry() {
        // Regression: joining all three fuzzily clears 0.85 against the second
        // entry (one surplus line on a long line is cheap in Indel terms), so
        // run length alone would swallow line 0. Best score wins: the exact
        // 0..1 and 1..3 matches beat it.
        let subs = pack(&[
            "Krótka kwestia pierwsza.",
            "Znacznie dłuższa druga kwestia, która nie zmieściła się w jednej linii.",
        ]);
        let hits = segment_lines(
            &subs,
            &[
                "Krótka kwestia pierwsza.",
                "Znacznie dłuższa druga kwestia,",
                "która nie zmieściła się w jednej linii.",
            ],
            THRESHOLD,
        );
        assert_eq!(ranges(&hits), [0..1, 1..3]);
    }

    #[test]
    fn ocr_noise_within_the_threshold_still_matches() {
        // The whole point of a fuzzy probe: OCR misreads a glyph or two.
        let subs = pack(&["Wszystko w porządku?", "Zupełnie inna kwestia mówcy."]);
        let hits = segment_lines(
            &subs,
            &["Wszystko w porzadku?", "Zupełnie inna kwestia mówcy."],
            THRESHOLD,
        );
        assert_eq!(ranges(&hits), [0..1, 1..2]);
    }

    #[test]
    fn blank_lines_are_not_matched() {
        let subs = pack(&["Wszystko w porządku?"]);
        let hits = segment_lines(&subs, &["   ", "Wszystko w porządku?"], THRESHOLD);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].range,
            1..2,
            "the blank must not be absorbed into the run"
        );
    }
}
