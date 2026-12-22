use std::time::{Duration, Instant};

use crate::subtitles_file::is_noisy_reading_of;
use crate::{DetectedSubtitle, FrameMeta, MatchOutcome, MatchResult, SubtitlesFile};

/// Tunable knobs for [`TypewriterMatcher`]. Defaults are conservative: the
/// matcher will only fire once a prefix clears the rival margin **and** the
/// needle either covers at least 65% of an entry or is long enough
/// ([`Self::min_unique_prefix_chars`]) to identify it on its own.
#[derive(Debug, Clone, Copy)]
pub struct TypewriterConfig {
    /// Minimum normalized similarity for a match to count as final.
    pub match_threshold: f64,
    /// Minimum needle length (in canonical chars) before prefix scanning runs.
    pub min_needle_chars: usize,
    /// Minimum fraction of the entry the needle must cover.
    pub min_coverage: f64,
    /// Needle length (in canonical chars) at which an unambiguous prefix may
    /// fire below [`Self::min_coverage`]. A long line caught mid-reveal is then
    /// voiced on the first capture instead of one capture interval later.
    pub min_unique_prefix_chars: usize,
    /// Score gap the best candidate must beat the runner-up by to fire early.
    pub rival_margin: f64,
    /// Idle window after the last growing detection before the matcher
    /// finalizes a pending line via a whole-text scan.
    pub finalize_after_idle: Duration,
    /// Idle window after a successful match during which same-line repeats
    /// are suppressed.
    pub fired_reset_after_idle: Duration,
}

impl Default for TypewriterConfig {
    fn default() -> Self {
        Self {
            match_threshold: 0.85,
            min_needle_chars: 8,
            min_coverage: 0.65,
            min_unique_prefix_chars: 20,
            rival_margin: 0.10,
            finalize_after_idle: Duration::from_millis(900),
            fired_reset_after_idle: Duration::from_secs(4),
        }
    }
}

#[derive(Debug)]
enum State {
    Idle,
    Pending {
        observed: String,
        deadline: Instant,
        meta: FrameMeta,
    },
    Fired {
        observed: String,
        until: Instant,
    },
}

/// FSM-based subtitle matcher that grows detections by prefix scan and
/// finalizes pending lines when their deadline fires.
#[derive(Debug)]
pub struct TypewriterMatcher {
    config: TypewriterConfig,
    state: State,
}

impl TypewriterMatcher {
    /// Builds a matcher with [`TypewriterConfig::default`] and the given
    /// `match_threshold`.
    #[must_use]
    pub fn new(match_threshold: f64) -> Self {
        Self::with_config(TypewriterConfig {
            match_threshold,
            ..TypewriterConfig::default()
        })
    }

    /// Builds a matcher with an explicit [`TypewriterConfig`].
    #[must_use]
    pub fn with_config(config: TypewriterConfig) -> Self {
        Self {
            config,
            state: State::Idle,
        }
    }

    /// Runs a single detection through the matcher FSM.
    pub fn on_text(
        &mut self,
        subtitles: &SubtitlesFile,
        detected: &DetectedSubtitle,
        now: Instant,
    ) -> MatchResult {
        let state = std::mem::replace(&mut self.state, State::Idle);
        match state {
            State::Idle => self.start_line(subtitles, detected, now),
            State::Pending {
                mut observed,
                deadline: _,
                meta: _,
            } => {
                let observed_canon = canonical(&observed);
                let detected_canon = canonical(&detected.text);
                if !same_line_canonical(
                    &observed_canon,
                    &detected_canon,
                    self.config.match_threshold,
                ) && !self.flickers(subtitles, &observed, &detected.text)
                {
                    return self.start_line(subtitles, detected, now);
                }
                let mut observed_canon_len = observed_canon.len();
                if detected_canon.len() >= observed_canon.len() {
                    observed.clone_from(&detected.text);
                    observed_canon_len = detected_canon.len();
                }
                let result =
                    self.try_early_fire_canonical(subtitles, &observed, observed_canon_len);
                if matches!(result.outcome, MatchOutcome::Match { .. }) {
                    self.state = State::Fired {
                        observed,
                        until: now + self.config.fired_reset_after_idle,
                    };
                } else {
                    self.state = State::Pending {
                        observed,
                        deadline: now + self.config.finalize_after_idle,
                        meta: FrameMeta::from(detected),
                    };
                }
                result
            }
            State::Fired {
                mut observed,
                until,
            } => {
                if now < until {
                    let observed_canon = canonical(&observed);
                    let detected_canon = canonical(&detected.text);
                    if same_line_canonical(
                        &observed_canon,
                        &detected_canon,
                        self.config.match_threshold,
                    ) || self.flickers(subtitles, &observed, &detected.text)
                    {
                        if detected_canon.len() >= observed_canon.len() {
                            observed.clone_from(&detected.text);
                        }
                        self.state = State::Fired {
                            observed,
                            until: now + self.config.fired_reset_after_idle,
                        };
                        return MatchResult::pending(0.0);
                    }
                }
                self.start_line(subtitles, detected, now)
            }
        }
    }

    /// Returns the deadline the session pump should sleep until before
    /// calling [`Self::on_deadline`]. `None` outside the `Pending` state.
    #[must_use]
    pub fn poll_deadline(&self) -> Option<Instant> {
        match &self.state {
            State::Pending { deadline, .. } => Some(*deadline),
            _ => None,
        }
    }

    /// Finalizes a pending line when `now >= deadline` via a whole-text scan.
    /// Returns the match result and the originally-captured [`FrameMeta`] so
    /// the session pump can emit one truthful per-emit perf log line.
    pub fn on_deadline(
        &mut self,
        subtitles: &SubtitlesFile,
        now: Instant,
    ) -> Option<(MatchResult, FrameMeta)> {
        let State::Pending {
            observed,
            deadline,
            meta,
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return None;
        };
        if now < deadline {
            self.state = State::Pending {
                observed,
                deadline,
                meta,
            };
            return None;
        }
        let started_at = Instant::now();
        let hit = subtitles.find_by_text_fuzzy_with_score(&observed, self.config.match_threshold);
        let fuzzy_ms = started_at.elapsed().as_secs_f64() * 1000.0;
        let result = match hit {
            Some((score, entry)) => {
                self.state = State::Fired {
                    observed,
                    until: now + self.config.fired_reset_after_idle,
                };
                MatchResult::matched(entry.id.clone(), entry.text.clone(), fuzzy_ms, score)
            }
            None => MatchResult::no_match(fuzzy_ms, 0.0),
        };
        Some((result, meta))
    }

    /// Whether two consecutive readings are one line whose diacritics or spaces
    /// the recognizer keeps losing (`Beda`, then `Będą`). Two readings that each
    /// spell a pack line of their own are two lines.
    fn flickers(&self, subtitles: &SubtitlesFile, previous: &str, current: &str) -> bool {
        if !is_noisy_reading_of(
            &canonical(previous),
            &canonical(current),
            self.config.match_threshold,
        ) {
            return false;
        }
        match (
            subtitles.find_by_text(previous),
            subtitles.find_by_text(current),
        ) {
            (Some(a), Some(b)) => a.id == b.id,
            _ => true,
        }
    }

    fn start_line(
        &mut self,
        subtitles: &SubtitlesFile,
        detected: &DetectedSubtitle,
        now: Instant,
    ) -> MatchResult {
        let result = self.try_early_fire(subtitles, &detected.text);
        if matches!(result.outcome, MatchOutcome::Match { .. }) {
            self.state = State::Fired {
                observed: detected.text.clone(),
                until: now + self.config.fired_reset_after_idle,
            };
        } else {
            self.state = State::Pending {
                observed: detected.text.clone(),
                deadline: now + self.config.finalize_after_idle,
                meta: FrameMeta::from(detected),
            };
        }
        result
    }

    fn try_early_fire(&self, subtitles: &SubtitlesFile, observed: &str) -> MatchResult {
        // `normalize_char_count` is `canonical`'s folding rules without the
        // buffer — this gate only needs the length.
        self.try_early_fire_canonical(
            subtitles,
            observed,
            crate::subtitles_file::normalize_char_count(observed),
        )
    }

    fn try_early_fire_canonical(
        &self,
        subtitles: &SubtitlesFile,
        observed: &str,
        observed_canon_len: usize,
    ) -> MatchResult {
        if observed_canon_len < self.config.min_needle_chars {
            return MatchResult::pending(0.0);
        }
        let started_at = Instant::now();
        let hits = subtitles.find_prefix_best(
            observed,
            self.config.match_threshold,
            (self.config.match_threshold - self.config.rival_margin).max(0.0),
        );
        let fuzzy_ms = started_at.elapsed().as_secs_f64() * 1000.0;
        let Some((hit, rival)) = hits else {
            return MatchResult::pending(fuzzy_ms);
        };
        let unambiguous =
            rival.is_none_or(|rival| hit.score - rival.score >= self.config.rival_margin);
        let covered = hit.coverage >= self.config.min_coverage
            || observed_canon_len >= self.config.min_unique_prefix_chars;
        if hit.score < self.config.match_threshold || !covered || !unambiguous {
            return MatchResult::pending(fuzzy_ms);
        }
        let entry = &subtitles.entries[hit.index];
        MatchResult::matched(entry.id.clone(), entry.text.clone(), fuzzy_ms, hit.score)
    }
}

fn canonical(text: &str) -> Vec<char> {
    crate::subtitles_file::normalize(text).chars().collect()
}

fn same_line_canonical(previous: &[char], current: &[char], threshold: f64) -> bool {
    if previous.is_empty() || current.is_empty() {
        return previous == current;
    }
    similarity_gte(previous, current, threshold)
        || prefix_extension(previous, current, threshold)
        || prefix_extension(current, previous, threshold)
}

fn similarity_gte(first: &[char], second: &[char], threshold: f64) -> bool {
    gr_rapidfuzz::distance::indel_normalized_similarity(first, second, threshold) >= threshold
}

fn prefix_extension(previous: &[char], current: &[char], threshold: f64) -> bool {
    current.len() > previous.len()
        && similarity_gte(previous, &current[..previous.len()], threshold)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn subtitles() -> SubtitlesFile {
        SubtitlesFile::parse(json!({
            "entries": [
                { "id": "alpha", "text": "Hello world alpha" },
                { "id": "beta", "text": "Hello world beta" },
                { "id": "other", "text": "Completely other line" },
                { "id": "short", "text": "Tak." }
            ]
        }))
        .unwrap()
    }

    fn detected(text: &str) -> DetectedSubtitle {
        DetectedSubtitle::new(text.to_owned(), 0.9)
    }

    #[test]
    fn growth_fires_once_when_disambiguated() {
        let subtitles = subtitles();
        let mut matcher = TypewriterMatcher::new(0.85);
        let now = Instant::now();
        assert_eq!(
            matcher
                .on_text(&subtitles, &detected("Hello wor"), now)
                .outcome,
            MatchOutcome::Pending
        );
        assert_eq!(
            matcher
                .on_text(
                    &subtitles,
                    &detected("Hello world"),
                    now + Duration::from_millis(200),
                )
                .outcome,
            MatchOutcome::Pending
        );
        assert!(matches!(
            matcher
                .on_text(
                    &subtitles,
                    &detected("Hello world alpha"),
                    now + Duration::from_millis(400),
                )
                .outcome,
            MatchOutcome::Match { .. }
        ));
        assert_eq!(
            matcher
                .on_text(
                    &subtitles,
                    &detected("Hello world alpha"),
                    now + Duration::from_millis(600),
                )
                .outcome,
            MatchOutcome::Pending
        );
    }

    /// A long line caught mid-reveal (Carpe Diem: 38 of 72 chars on the first
    /// capture) fires on that capture once the prefix alone is unambiguous,
    /// instead of waiting one capture interval for 65% coverage.
    #[test]
    fn long_unique_prefix_fires_below_coverage() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "long", "text": "Miałem ostatnio trochę problemów i nie mieliśmy czasu na spotkanie się." },
                { "id": "other", "text": "Miałem nadzieję, że przyjdziesz." }
            ]
        }))
        .unwrap();
        let mut matcher = TypewriterMatcher::new(0.85);
        let result = matcher.on_text(
            &subtitles,
            &detected("Miałem ostatnio trochę problemów i nie"),
            Instant::now(),
        );
        assert!(
            matches!(&result.outcome, MatchOutcome::Match { id, .. } if id.as_str() == "long"),
            "expected an early fire on the unique prefix, got {:?}",
            result.outcome
        );
    }

    #[test]
    fn long_prefix_shared_by_rivals_stays_pending() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "a", "text": "Hello world alpha and then a very long tail of words" },
                { "id": "b", "text": "Hello world alpha and then a different long ending" }
            ]
        }))
        .unwrap();
        let mut matcher = TypewriterMatcher::new(0.85);
        let result = matcher.on_text(
            &subtitles,
            &detected("Hello world alpha and then"),
            Instant::now(),
        );
        assert_eq!(result.outcome, MatchOutcome::Pending);
    }

    #[test]
    fn deadline_finalizes_short_line_and_miss_once() {
        let subtitles = subtitles();
        let now = Instant::now();
        let mut matcher = TypewriterMatcher::new(0.85);
        matcher.on_text(&subtitles, &detected("Tak."), now);
        let deadline = matcher.poll_deadline().unwrap();
        assert!(matcher
            .on_deadline(&subtitles, deadline - Duration::from_millis(1))
            .is_none());
        let (result, meta) = matcher.on_deadline(&subtitles, deadline).unwrap();
        assert!(matches!(result.outcome, MatchOutcome::Match { .. }));
        assert_eq!(meta.text, "Tak.");

        let mut matcher = TypewriterMatcher::new(0.85);
        matcher.on_text(&subtitles, &detected("Unknown line"), now);
        let deadline = matcher.poll_deadline().unwrap();
        let (result, _) = matcher.on_deadline(&subtitles, deadline).unwrap();
        assert_eq!(result.outcome, MatchOutcome::NoMatch);
        assert!(matcher.on_deadline(&subtitles, deadline).is_none());
    }

    #[test]
    fn unrelated_text_after_fired_starts_fresh() {
        let subtitles = subtitles();
        let now = Instant::now();
        let mut matcher = TypewriterMatcher::new(0.85);
        let first = matcher.on_text(&subtitles, &detected("Hello world alpha"), now);
        assert!(matches!(first.outcome, MatchOutcome::Match { .. }));
        let next = matcher.on_text(
            &subtitles,
            &detected("Completely other line"),
            now + Duration::from_millis(100),
        );
        assert!(matches!(next.outcome, MatchOutcome::Match { .. }));
    }

    #[test]
    fn noisy_growth_refreshes_deadline() {
        let subtitles = subtitles();
        let now = Instant::now();
        let mut matcher = TypewriterMatcher::new(0.85);
        matcher.on_text(&subtitles, &detected("Hello wor1"), now);
        let first_deadline = matcher.poll_deadline().unwrap();
        matcher.on_text(
            &subtitles,
            &detected("Hello world"),
            now + Duration::from_millis(300),
        );
        assert!(matcher.poll_deadline().unwrap() > first_deadline);
    }

    #[test]
    fn same_line_fires_again_after_reset() {
        let subtitles = subtitles();
        let now = Instant::now();
        let mut matcher = TypewriterMatcher::new(0.85);
        assert!(matches!(
            matcher
                .on_text(&subtitles, &detected("Hello world alpha"), now)
                .outcome,
            MatchOutcome::Match { .. }
        ));
        assert!(matches!(
            matcher
                .on_text(
                    &subtitles,
                    &detected("Hello world alpha"),
                    now + Duration::from_secs(5),
                )
                .outcome,
            MatchOutcome::Match { .. }
        ));
    }

    #[test]
    fn crossing_min_needle_chars_within_one_detection_fires_that_tick() {
        // Single, unambiguous entry so the only thing gating a match is the
        // min_needle_chars length check, not coverage or rival disambiguation.
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [{ "id": "greet", "text": "Hello world" }]
        }))
        .unwrap();
        let now = Instant::now();
        let mut matcher = TypewriterMatcher::new(0.85);

        // Establishes Pending with a canonical length (5) below min_needle_chars (8).
        assert_eq!(
            matcher.on_text(&subtitles, &detected("Hello"), now).outcome,
            MatchOutcome::Pending
        );

        // Grows past min_needle_chars within this single call: observed is
        // replaced with the longer detected text (canon len 9) in the same
        // tick that decides whether to early-fire. The gate must use the
        // updated length, not the stale pre-update one, or this match is
        // missed for a full tick.
        assert!(matches!(
            matcher
                .on_text(
                    &subtitles,
                    &detected("Hello wor"),
                    now + Duration::from_millis(200),
                )
                .outcome,
            MatchOutcome::Match { .. }
        ));
    }
}
