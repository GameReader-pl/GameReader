use std::time::Instant;

use crate::{MatchOutcome, MatchResult, SubtitlesFile};

/// Whole-text fuzzy subtitle matcher. Keeps a one-entry cache so an OCR
/// session that re-emits the same detection does not re-run the scan.
#[derive(Debug)]
pub struct WholeTextMatcher {
    threshold: f64,
    last: Option<(String, MatchOutcome)>,
}

impl WholeTextMatcher {
    /// Builds a matcher with the given fuzzy similarity floor (0.0–1.0).
    #[must_use]
    pub fn new(threshold: f64) -> Self {
        Self {
            threshold,
            last: None,
        }
    }

    /// Runs a detection through the matcher. Cache hits short-circuit with
    /// `fuzzy_ms = 0.0` and `fuzzy_score = 1.0`.
    pub fn on_text(&mut self, subtitles: &SubtitlesFile, text: &str) -> MatchResult {
        if let Some((_, outcome)) = self.last.as_ref().filter(|(previous, _)| previous == text) {
            return MatchResult {
                outcome: outcome.clone(),
                fuzzy_ms: 0.0,
                fuzzy_score: 1.0,
            };
        }
        let started_at = Instant::now();
        let hit = subtitles.find_by_text_fuzzy_with_score(text, self.threshold);
        let fuzzy_ms = started_at.elapsed().as_secs_f64() * 1000.0;
        let (outcome, fuzzy_score) = match hit {
            Some((score, entry)) => (
                MatchOutcome::Match {
                    id: entry.id.clone(),
                    text: entry.text.clone(),
                },
                score,
            ),
            None => (MatchOutcome::NoMatch, 0.0),
        };
        self.last = Some((text.to_owned(), outcome.clone()));
        MatchResult {
            outcome,
            fuzzy_ms,
            fuzzy_score,
        }
    }
}

pub(crate) fn exact_match(subtitles: &SubtitlesFile, text: &str) -> MatchResult {
    match subtitles.find_by_text(text) {
        Some(entry) => MatchResult::matched(entry.id.clone(), entry.text.clone(), 0.0, 0.0),
        None => MatchResult::no_match(0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn subtitles() -> SubtitlesFile {
        SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Gdzie go znajdę?" },
                { "id": "s2", "text": "Ich czas" }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn cache_reuses_match_and_no_match() {
        let subtitles = subtitles();
        let mut matcher = WholeTextMatcher::new(0.85);
        let first = matcher.on_text(&subtitles, "gdzie go znajdę");
        assert!(matches!(first.outcome, MatchOutcome::Match { .. }));
        let cached = matcher.on_text(&subtitles, "gdzie go znajdę");
        assert_eq!(cached.fuzzy_ms, 0.0);
        assert_eq!(cached.fuzzy_score, 1.0);

        let miss = matcher.on_text(&subtitles, "zupełnie obcy tekst");
        assert_eq!(miss.outcome, MatchOutcome::NoMatch);
        let cached_miss = matcher.on_text(&subtitles, "zupełnie obcy tekst");
        assert_eq!(cached_miss.outcome, MatchOutcome::NoMatch);
        assert_eq!(cached_miss.fuzzy_ms, 0.0);
        assert_eq!(cached_miss.fuzzy_score, 1.0);
    }

    #[test]
    fn exact_match_has_no_fuzzy_cost() {
        let result = exact_match(&subtitles(), "Ich czas");
        assert!(matches!(result.outcome, MatchOutcome::Match { .. }));
        assert_eq!(result.fuzzy_ms, 0.0);
        assert_eq!(result.fuzzy_score, 0.0);
    }
}
