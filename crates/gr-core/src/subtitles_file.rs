use crate::{SubtitleEntry, SubtitleId};

mod alphabet;
#[cfg(test)]
mod compact_tests;
mod exact;
mod index;
mod length_index;
mod lost_fragment;
mod noise_cost;
mod noisy_lookup;
mod noisy_needle;
mod ocr_confusion;
mod parse;
mod prefix;
mod rows;
mod starts_with;
mod starts_with_hit;
mod starts_with_scan;
mod top_candidates;
mod whole_text;
mod word_check;

use index::Index;
pub(crate) use noise_cost::is_noisy_reading_of;
pub(crate) use ocr_confusion::base_letter;

/// A single prefix-search hit returned by [`SubtitlesFile::find_prefix_best`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrefixHit {
    /// Normalized Indel similarity score in `[0.0, 1.0]`.
    pub score: f64,
    /// Index into [`SubtitlesFile::entries`].
    pub index: usize,
    /// Fraction of the entry's chars covered by the needle (`<= 1.0`).
    pub coverage: f64,
}

/// Subtitle text in pack order with a length-ordered, normalized search index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitlesFile {
    /// Parsed subtitle entries in pack order.
    pub entries: Vec<SubtitleEntry>,
    index: Index,
}

/// Raised when `subtitles.json` cannot be parsed into a [`SubtitlesFile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitlesError {
    reason: String,
}

impl SubtitlesError {
    /// Returns the human-readable parse-failure reason.
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl std::fmt::Display for SubtitlesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid subtitles file: {}", self.reason)
    }
}

impl std::error::Error for SubtitlesError {}

/// Default/fallback language preference: prefer Polish, then English, then
/// any other available language. Used when the caller does not specify a
/// language but the entry has variants.
pub fn default_language(languages: &[String]) -> Option<String> {
    if languages.is_empty() {
        return None;
    }
    for preferred in ["pl", "en"] {
        if languages.iter().any(|l| l == preferred) {
            return Some(preferred.to_owned());
        }
    }
    Some(languages[0].clone())
}

impl SubtitlesFile {
    /// Build a [`SubtitlesFile`] from parsed entries using the default/fallback
    /// language. Use [`Self::from_entries_for_language`] to index a specific
    /// language.
    #[must_use]
    pub fn from_entries(entries: Vec<SubtitleEntry>) -> Self {
        Self::from_entries_for_language(entries, None)
    }

    /// Build a [`SubtitlesFile`] from parsed entries, precomputing the parallel
    /// normalized-text index for the requested language.
    ///
    /// Each entry's `text` is resolved to that language too, so `entries[i].text`
    /// and `normalized[i]` always describe the same line. Without that, a
    /// bilingual pack matched a Polish reading against the Polish index but
    /// reported, persisted and re-scored the default (e.g. English) `text`.
    /// The per-locale `texts` slice is kept unchanged.
    #[must_use]
    pub fn from_entries_for_language(entries: Vec<SubtitleEntry>, language: Option<&str>) -> Self {
        let (entries, normalized) = Self::normalized_parts(entries, language);
        Self::from_indexed(entries, normalized)
    }

    fn normalized_parts(
        mut entries: Vec<SubtitleEntry>,
        language: Option<&str>,
    ) -> (Vec<SubtitleEntry>, Vec<String>) {
        for entry in &mut entries {
            if let Some(resolved) = entry.variant(language) {
                entry.text = resolved.to_owned();
            }
        }
        let normalized = entries.iter().map(|e| normalize(&e.text)).collect();
        (entries, normalized)
    }

    /// Build the runtime index from the parallel rows and normalized strings in a sidecar.
    ///
    /// # Panics
    /// Panics if the row counts differ or the index exceeds the 32-bit offset range.
    #[must_use]
    pub fn from_indexed(entries: Vec<SubtitleEntry>, normalized: Vec<impl AsRef<str>>) -> Self {
        assert_eq!(
            entries.len(),
            normalized.len(),
            "normalized must be parallel to entries"
        );
        Self {
            entries,
            index: Index::build(&normalized),
        }
    }

    /// Recover the entries and normalized strings in original pack order.
    #[must_use]
    pub fn into_parts(self) -> (Vec<SubtitleEntry>, Vec<String>) {
        (self.entries, self.index.unpack())
    }

    /// Estimated heap bytes for the runtime index and subtitle rows, excluding
    /// allocator overhead, spare string capacity and the separate audio index.
    #[must_use]
    pub fn estimated_heap_bytes(&self) -> usize {
        let contents: usize = self
            .entries
            .iter()
            .map(|entry| {
                let variants: usize = entry
                    .texts
                    .iter()
                    .map(|(key, text)| key.len() + text.len())
                    .sum();
                entry.id.as_str().len()
                    + entry.text.len()
                    + size_of_val(entry.texts.as_ref())
                    + variants
            })
            .sum();
        self.entries.capacity() * size_of::<SubtitleEntry>() + contents + self.index.heap_bytes()
    }
}

/// Lowercase, drop punctuation, then collapse whitespace — applied identically
/// to the needle and every pack entry, so scoring always compares like with
/// like. Punctuation is the noisiest part of OCR output: an ellipsis "…" is
/// read as "." or dropped entirely, a comma vanishes. On a short line like
/// "że…" a one-character punctuation delta alone can push the normalized Indel
/// similarity below the match floor (0.85), so "że…" in the pack never matches
/// an OCR "że." — matching on words instead makes the scan robust to that
/// noise. Non-alphanumerics become spaces so "word,word" splits into two words
/// rather than fusing; `is_alphanumeric` is Unicode-aware and preserves Polish
/// diacritics.
///
/// `pub(crate)` so the subtitle matchers (notably
/// `crate::matching::StartsWithMatcher`'s continuation-suppression check) can
/// fold detection / entry text identically before doing substring compares.
/// NOTE: `normalize`'s output is persisted in the pack-index sidecar — any
/// change here must bump `MAGIC` in gr-library's `pack_index/codec.rs` so
/// stale sidecars rebuild.
pub(crate) fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_was_space = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            last_was_space = false;
        } else if !last_was_space {
            out.push(' ');
            last_was_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Counts `normalize(text)`'s chars without allocating the buffer — for
/// callers that only need a length (e.g. a "grew at least this much" gate).
/// Kept beside `normalize` so the two can never diverge.
pub(crate) fn normalize_char_count(text: &str) -> usize {
    let mut count = 0usize;
    let mut last_was_space = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            for _lc in c.to_lowercase() {
                count += 1;
            }
            last_was_space = false;
        } else if !last_was_space {
            count += 1;
            last_was_space = true;
        }
    }
    if last_was_space && count > 0 {
        count -= 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{normalize, normalize_char_count, SubtitlesFile};

    #[test]
    fn normalize_char_count_agrees_with_normalize_len() {
        for text in [
            "Hello,   World!",
            "   leading and trailing   ",
            "",
            "   ",
            "a-b-c",
            "ŻÓŁW",
            "Nie ma czasu! Słuchaj uważnie: wróć do domu.",
        ] {
            assert_eq!(
                normalize_char_count(text),
                normalize(text).chars().count(),
                "mismatch for {text:?}"
            );
        }
    }

    #[test]
    fn normalize_folds_case_whitespace_and_punctuation() {
        assert_eq!(normalize("Hello,   World!"), "hello world");
        assert_eq!(
            normalize("   leading and trailing   "),
            "leading and trailing"
        );
        assert_eq!(normalize(""), "");
        assert_eq!(normalize("   "), "");
        assert_eq!(normalize("a-b-c"), "a b c");
        assert_eq!(normalize("ŻÓŁW"), "żółw");
    }

    #[test]
    fn parse_reads_entries_and_ignores_extra_fields() {
        let file = SubtitlesFile::parse(json!({
            "schema_version": "1.0.0",
            "entries": [
                { "id": "subtitle_000001", "text": "(wzdycha) Gdzie go znajdę?" },
                { "id": "subtitle_000002", "text": "Ich czas jeszcze nie nadszedł!" },
            ],
        }))
        .unwrap();

        assert_eq!(file.entries.len(), 2);
        assert_eq!(file.entries[0].id.as_str(), "subtitle_000001");
        assert_eq!(file.entries[0].text, "(wzdycha) Gdzie go znajdę?");
    }

    fn bilingual_entries() -> Vec<crate::SubtitleEntry> {
        SubtitlesFile::parse(json!({
            "entries": [{
                "id": "line",
                "text": "That's how shit works, ain't it?",
                "text_pl": "Tak działa ten biznes, nie?",
                "text_en": "That's how shit works, ain't it?",
            }],
        }))
        .unwrap()
        .into_parts()
        .0
    }

    #[test]
    fn language_index_reports_the_matched_text_in_that_language() {
        // Regression: a Polish reading resolved through the Polish index but
        // the match carried the default English `text`, so the session log
        // claimed an English subtitle was read in a Polish-only game.
        let file = SubtitlesFile::from_entries_for_language(bilingual_entries(), Some("pl"));
        let (_, hit) = file
            .find_by_text_fuzzy_with_score("Tak działa ten biznes, nie?", 0.85)
            .unwrap();
        assert_eq!(hit.id.as_str(), "line");
        assert_eq!(hit.text, "Tak działa ten biznes, nie?");
        assert_eq!(hit.texts.len(), 2, "locale variants stay available");
    }

    #[test]
    fn language_index_without_that_language_keeps_the_default_text() {
        let file = SubtitlesFile::from_entries_for_language(bilingual_entries(), Some("de"));
        assert_eq!(file.entries[0].text, "That's how shit works, ain't it?");
    }

    #[test]
    fn missing_default_text_falls_back_to_the_preferred_language() {
        // `HashMap` order is random; the fallback must not be.
        for _ in 0..20 {
            let file = SubtitlesFile::parse(json!({
                "entries": [{ "id": "a", "text_en": "Hello", "text_pl": "Cześć", "text_de": "Hallo" }],
            }))
            .unwrap();
            assert_eq!(file.entries[0].text, "Cześć");
        }
    }

    #[test]
    fn from_reader_matches_parse() {
        let json = br#"{
            "schema_version": "1.0.0",
            "entries": [
                { "id": "subtitle_000001", "text": "Gdzie go znajde?" },
                { "id": "subtitle_000002", "text": "Ich czas nie nadszedl!" }
            ]
        }"#;
        let file = SubtitlesFile::from_reader(&json[..]).unwrap();
        assert_eq!(file.entries.len(), 2);
        assert_eq!(file.entries[0].id.as_str(), "subtitle_000001");
    }

    #[test]
    fn from_reader_rejects_empty_id() {
        let json = br#"{ "entries": [ { "id": "", "text": "x" } ] }"#;
        let err = SubtitlesFile::from_reader(&json[..]).unwrap_err();
        assert!(err.to_string().contains("empty id"), "got: {err}");
    }

    #[test]
    fn parse_accepts_missing_entries_as_empty() {
        let file = SubtitlesFile::parse(json!({ "schema_version": "1.0.0" })).unwrap();
        assert!(file.entries.is_empty());
    }

    #[test]
    fn parse_rejects_empty_id() {
        let err = SubtitlesFile::parse(json!({
            "entries": [ { "id": "", "text": "x" } ],
        }))
        .unwrap_err();
        assert!(err.to_string().contains("empty id"), "got: {err}");
    }

    #[test]
    fn parse_rejects_entry_missing_text() {
        let err = SubtitlesFile::parse(json!({
            "entries": [ { "id": "a" } ],
        }))
        .unwrap_err();
        assert!(!err.to_string().is_empty());
    }

    #[test]
    fn find_by_text_matches_ignoring_case_and_whitespace() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "subtitle_000004", "text": "...Kowal... Odnajdź kowala..." },
            ],
        }))
        .unwrap();

        let hit = file
            .find_by_text("   ...KOWAL...   Odnajdź   kowala...  ")
            .unwrap();
        assert_eq!(hit.id.as_str(), "subtitle_000004");
    }

    #[test]
    fn find_by_text_returns_none_for_unknown_or_blank() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "a", "text": "hello" } ],
        }))
        .unwrap();
        assert!(file.find_by_text("goodbye").is_none());
        assert!(file.find_by_text("   ").is_none());
    }

    #[test]
    fn find_by_text_fuzzy_tolerates_recognition_noise() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Ich czas jeszcze nie nadszedł!" },
                { "id": "s2", "text": "Gdzie go znajdę?" },
            ],
        }))
        .unwrap();

        // A dropped diacritic + a misread glyph should still resolve to s1.
        let hit = file
            .find_by_text_fuzzy("Ich czas jeszcze nie nadszedl!", 0.85)
            .unwrap();
        assert_eq!(hit.id.as_str(), "s1");
    }

    #[test]
    fn find_by_text_fuzzy_matches_across_punctuation_noise() {
        // Regression: the pack line ends in an ellipsis but OCR read a single
        // period ("że." — or could drop it entirely). Keeping punctuation, the
        // normalized Indel similarity of "że..." vs "że." is 0.75, below the 0.85
        // floor, so audio never played. Stripping punctuation makes both sides
        // "że" → exact match above the floor.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "że..." },
                { "id": "s2", "text": "Coś zupełnie innego" },
            ],
        }))
        .unwrap();

        for ocr in ["że.", "że", "że…", "  że...  "] {
            let hit = file.find_by_text_fuzzy(ocr, 0.85).unwrap();
            assert_eq!(hit.id.as_str(), "s1", "OCR {ocr:?} should match \"że...\"");
        }
    }

    #[test]
    fn find_by_text_fuzzy_rejects_below_threshold() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Hello there general" } ],
        }))
        .unwrap();
        assert!(file
            .find_by_text_fuzzy("something completely different", 0.85)
            .is_none());
        assert!(file.find_by_text_fuzzy("   ", 0.85).is_none());
    }

    #[test]
    fn find_by_text_fuzzy_breaks_ties_by_lowest_index() {
        // Two entries that normalize identically score the same against the
        // needle; the parallel scan must deterministically return the first
        // (lowest-index) one, matching the old serial "first wins" behaviour.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "first", "text": "Odnajdz kowala" },
                { "id": "second", "text": "Odnajdz kowala" },
            ],
        }))
        .unwrap();

        for _ in 0..50 {
            let hit = file.find_by_text_fuzzy("Odnajdz kowala", 0.9).unwrap();
            assert_eq!(hit.id.as_str(), "first");
        }
    }

    /// The RDR2 pair that exposed this: a line and the next subtitle quoting it
    /// back. `normalize` maps every non-alphanumeric to a space, so both
    /// collapse to "przymknij się co" and the exact-index short-circuit makes
    /// the second entry unreachable by any input.
    fn quoted_pair() -> SubtitlesFile {
        SubtitlesFile::parse(json!({
            "entries": [
                { "id": "subtitle_133910", "text": "Przymknij się, co?" },
                { "id": "subtitle_133911", "text": "„Przymknij się, co?”." },
            ],
        }))
        .unwrap()
    }

    #[test]
    fn punctuation_only_collision_resolves_to_the_matching_entry() {
        let file = quoted_pair();
        assert_eq!(
            file.find_by_text_fuzzy_with_score("„Przymknij się, co?”.", 0.85)
                .unwrap()
                .1
                .id
                .as_str(),
            "subtitle_133911"
        );
        assert_eq!(
            file.find_by_text_fuzzy_with_score("Przymknij się, co?", 0.85)
                .unwrap()
                .1
                .id
                .as_str(),
            "subtitle_133910"
        );
    }

    #[test]
    fn punctuation_only_collision_resolves_the_reading_ocr_actually_produces() {
        // Taken verbatim from a session log: the recognizer drops the opening
        // „ and flattens the closing ” to ". Scored against the raw entry texts
        // this reading is *closer* to the unquoted line (0.95) than to its own
        // (0.93), which is why the tie-break has to fold glyph classes first.
        let file = quoted_pair();
        assert_eq!(
            file.find_by_text_fuzzy_with_score("Przymknij się, co?\".", 0.85)
                .unwrap()
                .1
                .id
                .as_str(),
            "subtitle_133911"
        );
    }

    #[test]
    fn punctuation_only_collision_resolves_on_the_exact_path_too() {
        // The HOOK provider's entry point reads the game's own buffer, so its
        // text is character-correct and must land on the right entry.
        let file = quoted_pair();
        assert_eq!(
            file.find_by_text("„Przymknij się, co?”.")
                .unwrap()
                .id
                .as_str(),
            "subtitle_133911"
        );
        assert_eq!(
            file.find_by_text("Przymknij się, co?").unwrap().id.as_str(),
            "subtitle_133910"
        );
    }

    #[test]
    fn from_indexed_builds_a_searchable_index_without_recomputing() {
        let entries = vec![
            crate::SubtitleEntry {
                id: crate::SubtitleId::new("s1"),
                text: "Gdzie go znajdę?".to_owned(),
                texts: Default::default(),
            },
            crate::SubtitleEntry {
                id: crate::SubtitleId::new("s2"),
                text: "Ich czas".to_owned(),
                texts: Default::default(),
            },
        ];
        // Precomputed normalized text (as a sidecar would persist it) — matches
        // `normalize`, which strips punctuation (no trailing "?").
        let normalized = vec!["gdzie go znajdę".to_owned(), "ich czas".to_owned()];
        let file = SubtitlesFile::from_indexed(entries, normalized);

        assert_eq!(
            file.find_by_text("  GDZIE   go  znajdę?")
                .unwrap()
                .id
                .as_str(),
            "s1"
        );
        assert_eq!(
            file.find_by_text_fuzzy("ich czas", 0.9)
                .unwrap()
                .id
                .as_str(),
            "s2"
        );
    }

    #[test]
    fn find_by_text_fuzzy_picks_the_closest_entry() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Odnajdź kowala w mieście" },
                { "id": "s2", "text": "Odnajdź kowala w miescie na rynku" },
            ],
        }))
        .unwrap();

        let hit = file
            .find_by_text_fuzzy("Odnajdz kowala w miescie", 0.7)
            .unwrap();
        assert_eq!(
            hit.id.as_str(),
            "s1",
            "should pick the closest, not merely the first above threshold"
        );
    }

    #[test]
    fn find_by_text_fuzzy_with_score_returns_score_for_exact_match() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Gdzie go znajdę?" },
                { "id": "s2", "text": "Ich czas" },
            ],
        }))
        .unwrap();

        let (score, hit) = file
            .find_by_text_fuzzy_with_score("gdzie go znajdę?", 0.85)
            .unwrap();
        assert_eq!(hit.id.as_str(), "s1");
        assert!((score - 1.0).abs() < f64::EPSILON, "exact match scores 1.0");
    }

    #[test]
    fn find_by_text_fuzzy_with_score_rejects_below_threshold() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Hello there general" } ],
        }))
        .unwrap();
        assert!(file
            .find_by_text_fuzzy_with_score("something completely different", 0.85)
            .is_none());
        assert!(file.find_by_text_fuzzy_with_score("   ", 0.85).is_none());
    }

    #[test]
    fn exact_lookup_returns_lowest_duplicate_index() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "first", "text": "Tak." },
                { "id": "second", "text": "TAK" }
            ]
        }))
        .unwrap();
        assert_eq!(file.find_by_text("tak").unwrap().id.as_str(), "first");
    }

    #[test]
    fn prefix_search_returns_best_and_distinct_rival() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "alpha", "text": "Hello world alpha" },
                { "id": "beta", "text": "Hello world beta" }
            ]
        }))
        .unwrap();
        let (best, rival) = file.find_prefix_best("Hello world", 0.85, 0.75).unwrap();
        assert_eq!(best.index, 0);
        assert_eq!(rival.unwrap().index, 1);
        assert_eq!(best.score, 1.0);
    }

    #[test]
    fn prefix_search_excludes_duplicate_text_from_rival() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "first", "text": "Hello world alpha" },
                { "id": "duplicate", "text": "Hello world alpha" },
                { "id": "rival", "text": "Hello world beta" }
            ]
        }))
        .unwrap();
        let (best, rival) = file.find_prefix_best("Hello world", 0.85, 0.75).unwrap();
        assert_eq!(best.index, 0);
        assert_eq!(rival.unwrap().index, 2);
    }

    #[test]
    fn prefix_search_reports_coverage_and_long_needle_score() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "entry", "text": "abcdefghij" } ]
        }))
        .unwrap();
        let (half, _) = file.find_prefix_best("abcde", 0.85, 0.75).unwrap();
        assert!((half.coverage - 0.5).abs() < f64::EPSILON);
        let (long, _) = file.find_prefix_best("abcdefghij extra", 0.6, 0.5).unwrap();
        assert_eq!(long.coverage, 1.0);
        assert!(long.score < 1.0);
    }

    #[test]
    fn prefix_search_keeps_sub_fire_cutoff_rival() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "best", "text": "abcdefghij tail" },
                { "id": "rival", "text": "abcdefghxy tail" }
            ]
        }))
        .unwrap();
        let (best, rival) = file.find_prefix_best("abcdefghij", 0.85, 0.75).unwrap();
        assert_eq!(best.index, 0);
        let rival = rival.unwrap();
        assert!(rival.score < 0.85);
        assert!(rival.score >= 0.75);
    }

    #[test]
    fn prefix_search_ties_use_lowest_index() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "first", "text": "shared prefix alpha" },
                { "id": "second", "text": "shared prefix beta" }
            ]
        }))
        .unwrap();
        let (best, rival) = file.find_prefix_best("shared prefix", 0.85, 0.75).unwrap();
        assert_eq!(best.index, 0);
        assert_eq!(rival.unwrap().index, 1);
    }

    #[test]
    fn prefix_search_rejects_blank_or_below_fire_cutoff() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "entry", "text": "abcdefghij" } ]
        }))
        .unwrap();
        assert!(file.find_prefix_best("   ", 0.85, 0.75).is_none());
        assert!(file.find_prefix_best("abcdxxxxxx", 0.85, 0.3).is_none());
    }

    #[test]
    fn starts_with_matches_detection_carrying_trailing_content() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Hello world alpha" },
                { "id": "s2", "text": "Completely other line" },
            ],
        }))
        .unwrap();
        let (score, hit) = file
            .find_starts_with_best("Hello world alpha and then some more", 0.85)
            .unwrap();
        assert_eq!(hit.id.as_str(), "s1");
        assert!(
            (score - 1.0).abs() < f64::EPSILON,
            "clean prefix scores 1.0"
        );
    }

    #[test]
    fn starts_with_picks_the_longest_matching_line() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Hello" },
                { "id": "long", "text": "Hello world alpha" },
            ],
        }))
        .unwrap();
        let (_, hit) = file
            .find_starts_with_best("Hello world alpha and more", 0.85)
            .unwrap();
        assert_eq!(
            hit.id.as_str(),
            "long",
            "the most specific (longest) prefix wins"
        );
    }

    #[test]
    fn starts_with_tolerates_recognition_noise_in_the_prefix() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Ich czas jeszcze nie nadszedł" } ],
        }))
        .unwrap();
        // Dropped diacritic in the prefix, plus trailing content after it.
        let hit = file
            .find_starts_with_best("Ich czas jeszcze nie nadszedl, powiedział", 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "s1");
    }

    #[test]
    fn starts_with_rejects_when_detection_does_not_begin_with_a_line() {
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Hello world alpha" } ],
        }))
        .unwrap();
        // Trailing junk is fine, but a mismatched *start* is not.
        assert!(file
            .find_starts_with_best("Something else, Hello world alpha", 0.85)
            .is_none());
        assert!(file
            .find_starts_with_best("Zupełnie inny początek", 0.85)
            .is_none());
        assert!(file.find_starts_with_best("   ", 0.85).is_none());
    }

    #[test]
    fn starts_with_matches_truncated_capture_of_a_longer_line() {
        // A capture that stops before the line finished rendering is still the
        // line's beginning, so it must resolve to the full line.
        let file = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Hello world alpha beta gamma delta" } ],
        }))
        .unwrap();
        let hit = file
            .find_starts_with_best("Hello world alpha", 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "s1");
    }

    #[test]
    fn starts_with_prefers_long_line_over_short_line_sharing_the_opening() {
        // Regression for the reported OCR case: a long capture (noisy + truncated
        // before the tail) shares only its first word with a short "Hmmm?" entry
        // but a ~110-char run with the full line, so the full line must win.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Hmmm?" },
                { "id": "long", "text": "Hmmm. Nie tak łatwo to złamać. Sprytne wykorzystanie pradawnych języków. Może gdybym tylko. Och. Och! To coś jakby podręcznik różnych technik odbierania życia!" },
            ],
        }))
        .unwrap();
        let ocr = "Hmmm. Nie tak tatwo to złamać Sprytne wykorzystanie pradawnych języków. Może gdybym tylko... Och... Och! To coś jakby";
        let hit = file
            .find_starts_with_best(ocr, 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "long");
    }

    #[test]
    fn starts_with_keeps_the_exact_short_line_over_a_longer_one_it_opens() {
        // Regression for the reported OCR case: a full short capture must resolve
        // to the short line, not the longer line that merely begins with the same
        // word. The long line is listed first (lower index) to prove length, not
        // index order, is what selects the short line.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "long", "text": "Proszę, ser Roberto. Najlepiej będzie, jak pan trochę odpocznie." },
                { "id": "short", "text": "Proszę." },
            ],
        }))
        .unwrap();
        let hit = file
            .find_starts_with_best("Proszę.", 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "short");
    }

    #[test]
    fn starts_with_exact_ties_keep_pack_order_even_when_punctuation_differs() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "long", "text": "Łódź już czeka na nas." },
                { "id": "first", "text": "Łódź już czeka!" },
                { "id": "second", "text": "Łódź już czeka?" },
                { "id": "tail", "text": "Zobacz, łódź już czeka." },
            ],
        }))
        .expect("valid subtitle pack");
        let text = "Łódź już czeka?";
        assert_eq!(
            file.find_starts_with_best(text, 0.85),
            Some((1.0, &file.entries[1]))
        );
        assert_eq!(
            file.find_by_text(text).expect("whole text hit").id.as_str(),
            "second"
        );
    }

    #[test]
    fn starts_with_breaks_length_ties_by_lowest_index() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "first", "text": "Odnajdz kowala" },
                { "id": "second", "text": "Odnajdz kowala" },
            ],
        }))
        .unwrap();
        for _ in 0..50 {
            let (_, hit) = file
                .find_starts_with_best("Odnajdz kowala teraz", 0.85)
                .unwrap();
            assert_eq!(hit.id.as_str(), "first");
        }
    }

    #[test]
    fn starts_with_picks_long_entry_when_detection_is_a_truncation_sharing_only_first_word() {
        // Regression: a long capture truncated mid-line shares only its opening
        // word with a much shorter entry. Under the old `len_diff`-only ranking
        // the short entry won (`|3 − 199| < |700 − 199|`); the correct answer
        // is the long entry, because the agreeing prefix is ~199 chars long,
        // not 3. Inputs taken verbatim from the user's Polish session.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Nie." },
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je znaleźć. Za nimi znajduje się skrzynia. Z kluczem, który otworzy kolejne. Zrozumiałeś?"
                },
            ],
        }))
        .unwrap();
        let detection = "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je";
        let hit = file
            .find_starts_with_best(detection, 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "long");
    }

    #[test]
    fn starts_with_picks_long_entry_when_only_a_tail_substring_is_detected() {
        // Regression: a long subtitle is rendered by the game split across
        // 3 visible lines (word-wrap), and the only OCR capture ever seen
        // is the tail line — its first word (`"ale"`) just happens to be
        // the whole short entry too. Under the old prefix-only scan the
        // matcher returned the short entry and the wrong audio played. The
        // substring-mode pass picks the long entry instead because the tail
        // is a 31-char substring of the long entry's text, and 31 > 3 by
        // the longest-matching-run ranking.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Ale." },
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je znaleźć. Za nimi znajduje się skrzynia. Zabierz WSZYSTKO, co znajdziesz w środku. Sporo rzeczy może ci się wydać dziwnych, ale wszystkie są istotne. Zrozumiałeś?"
                },
            ],
        }))
        .unwrap();
        let detection = "ale wszystkie są istotne. Zrozumiałeś?";
        let hit = file
            .find_starts_with_best(detection, 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "long");
    }

    #[test]
    fn starts_with_picks_long_entry_when_tail_substring_has_ocr_noise() {
        // Regression for the same bug as the test above, but with one
        // dropped diacritic on the noisy OCR tail — the exact substring
        // containment check (which requires byte-identical equality of
        // normalized chars) misses, so the matcher has to fall back to
        // fuzzy substring (`partial_ratio`-style full-window scan, gated
        // by `src_end - src_start == needle_len` so partial_ratio's
        // head/tail-of-a-head bias does not let a 3-char `"ale"` partial
        // tie the long entry). With the fuzzy pass in place the long
        // entry still wins on the longest-matching-run primary key
        // (`common = 32 > 3`).
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Ale." },
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je znaleźć. Za nimi znajduje się skrzynia. Zabierz WSZYSTKO, co znajdziesz w środku. Sporo rzeczy może ci się wydać dziwnych, ale wszystkie są istotne. Zrozumiałeś?"
                },
            ],
        }))
        .unwrap();
        // OCR misreads `Zrozumiałeś` (last char `ł`) as plain ASCII `l`.
        let noisy_detection = "ale wszystkie sa istotne. Zrozumiales?";
        let hit = file
            .find_starts_with_best(noisy_detection, 0.85)
            .map(|(_, entry)| entry)
            .unwrap();
        assert_eq!(hit.id.as_str(), "long");
    }

    #[test]
    fn starts_with_reports_nothing_when_only_a_first_word_agrees() {
        // A 36-char detection agreeing with a 3-char entry on three chars is
        // not evidence of anything, so the scan reports no match rather than
        // handing the pump a line to play. (When the detection really is a
        // wrapped tail, `StartsWithMatcher` has already absorbed it as a
        // continuation before the scan ever runs.)
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Ale." },
                {
                    "id": "long",
                    "text": "Coś zupełnie innego, bez słowa ale w środku, tak żeby tryb fuzzy nie miał czego łapać."
                },
            ],
        }))
        .unwrap();
        let result = file.find_starts_with_best("ale wszystkie sa istotne. Zrozumiales?", 0.85);
        assert!(
            result.is_none(),
            "a shared first word must not resolve to the short line; got {result:?}"
        );
    }

    #[test]
    fn starts_with_alone_cannot_tell_a_page_opening_from_the_line_it_spells() {
        // Documents *why* `StartsWithMatcher` owns the continuation decision.
        // `"Ale"` is a mid-render capture of the long line's third page, but
        // the scan is stateless: `"Ale."` is a complete entry with a zero
        // length gap, so it legitimately wins here. Only the matcher knows
        // that the long line is currently being spoken.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Ale." },
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. Sporo rzeczy może ci się wydać dziwnych, ale wszystkie są istotne. Zrozumiałeś?"
                },
            ],
        }))
        .unwrap();
        let (_, hit) = file.find_starts_with_best("Ale", 0.85).unwrap();
        assert_eq!(hit.id.as_str(), "short");
    }

    #[test]
    fn starts_with_rejects_a_short_detection_buried_inside_a_long_entry() {
        // Regression, verbatim from the user's pack: `"Ezio!"` normalizes to
        // four chars that occur inside the ordinary word `"znaleziona"`, so
        // containment fired on a 118-char line the detection has nothing to do
        // with — and, with no `"Ezio!"` entry to compete, won outright and
        // played two sentences of unrelated dialogue. Four agreeing characters
        // out of 118 are a coincidence; the honest answer is no match.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                {
                    "id": "long",
                    "text": "Abstergo chce wymienić Rajskie Jabłko. Umożliwi to znaleziona przez ciebie mapa. Inni Asasyni. zrobią, co w ich mocy. Ale."
                },
            ],
        }))
        .unwrap();
        assert!(
            file.find_starts_with_best("Ezio!", 0.85).is_none(),
            "a four-char detection must not match a line that merely contains those chars"
        );

        // With the line actually in the pack it resolves to it, of course.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "ezio", "text": "Ezio!" },
                {
                    "id": "long",
                    "text": "Abstergo chce wymienić Rajskie Jabłko. Umożliwi to znaleziona przez ciebie mapa."
                },
            ],
        }))
        .unwrap();
        let (_, hit) = file.find_starts_with_best("Ezio!", 0.85).unwrap();
        assert_eq!(hit.id.as_str(), "ezio");
    }

    #[test]
    fn starts_with_rejects_a_label_that_is_only_part_of_a_word_inside_a_long_entry() {
        // Logged from a real session: the menu button "KONTYNUUJ" claimed the
        // "...Zanim kontynuujesz..." hint with a perfect score because the
        // letters appear inside the word "kontynuujesz".
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "hint", "text": "Niektóre czynności nie mają przypisanego klawisza. Zanim kontynuujesz, upewnij się, że wszystkie posiadają przypisanie." },
            ],
        }))
        .unwrap();
        assert!(file.find_starts_with_best("KONTYNUUJ", 0.85).is_none());
    }

    #[test]
    fn starts_with_still_matches_a_whole_word_tail_and_a_truncated_opening() {
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "line", "text": "Wracaj do domu zanim zacznie się burza nad miastem." },
            ],
        }))
        .unwrap();
        let (_, tail) = file
            .find_starts_with_best("zacznie się burza nad miastem", 0.85)
            .unwrap();
        assert_eq!(tail.id.as_str(), "line");
        let (_, opening) = file
            .find_starts_with_best("Wracaj do domu zan", 0.85)
            .unwrap();
        assert_eq!(opening.id.as_str(), "line");
    }

    #[test]
    fn starts_with_skips_fuzzy_containment_for_very_short_detections() {
        // A three-character detection is a substring of half a real pack.
        // Only *exact* containment counts below `MIN_FUZZY_SUBSTRING_CHARS`,
        // so a noisy short needle cannot claim `common = needle_len` against
        // an unrelated long entry and outrank the line it actually is.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Tak." },
                { "id": "long", "text": "Taka jest kolej rzeczy w tym mieście i nikt tego nie zmieni." },
            ],
        }))
        .unwrap();
        let (_, hit) = file.find_starts_with_best("Tak", 0.85).unwrap();
        assert_eq!(hit.id.as_str(), "short");
    }

    #[test]
    fn starts_with_prefers_the_exact_agreement_over_a_noisy_one_of_equal_length() {
        // Same matching run and same length gap: the higher score must win,
        // which it could not when `len_diff` outranked `score`.
        let file = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "noisy", "text": "Odnajdz kowaia w miescie" },
                { "id": "exact", "text": "Odnajdz kowala w miescie" },
            ],
        }))
        .unwrap();
        for _ in 0..50 {
            let (_, hit) = file
                .find_starts_with_best("Odnajdz kowala w miescie", 0.85)
                .unwrap();
            assert_eq!(hit.id.as_str(), "exact");
        }
    }
}

#[cfg(test)]
mod logged_rdr2_regression {
    use super::SubtitlesFile;
    use serde_json::json;

    /// The two consecutive RDR2 lines, and the readings a session log shows the
    /// recognizer actually produced for them. Walks the decision the session
    /// pump makes: each reading must resolve to its *own* entry, because the
    /// pump collapses repeats by resolved id and identical ids would silence
    /// the second line.
    #[test]
    fn the_two_readings_resolve_to_different_entries() {
        let pack = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "subtitle_133908", "text": "Wiesz, widziałem w życiu wiele wariactw, ale Micah..." },
                { "id": "subtitle_133909", "text": "„Widziałem w życiu wiele wariactw”." },
                { "id": "subtitle_133910", "text": "Przymknij się, co?" },
                { "id": "subtitle_133911", "text": "„Przymknij się, co?”." },
                { "id": "subtitle_133912", "text": "Siedź cicho, koleżko." },
            ],
        }))
        .unwrap();

        let resolve = |reading: &str| {
            pack.find_by_text_fuzzy_with_score(reading, 0.85)
                .unwrap_or_else(|| panic!("{reading:?} matched nothing"))
                .1
                .id
                .as_str()
                .to_owned()
        };

        // Readings copied verbatim from gamereader.log.
        assert_eq!(resolve("Przymknij się, co?"), "subtitle_133910");
        assert_eq!(resolve("Przymknij się, co?\"."), "subtitle_133911");
        // The neighbouring pair in the same scene, which already worked.
        assert_eq!(
            resolve("Wiesz, widziałem w życiu wiele wariactw, ale Micah..."),
            "subtitle_133908"
        );
        assert_eq!(
            resolve("Widziałem w życiu wiele wariactw\"."),
            "subtitle_133909"
        );
    }
}
