mod fragment_range;
mod phrase_range;
mod segment;
mod segment_starts_with;
mod speaker_strip;
mod starts_with;
mod tail_overhang;
mod typewriter;
mod typewriter_cadence;
mod whole_text;

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::hook_match_strategy::HookMatchStrategy;
use crate::settings::MatchStrategy;
use crate::{DetectedSubtitle, SubtitleId, SubtitlesFile};

pub use fragment_range::{subtitle_fragment_range, ANCHOR_SLACK_CHARS, FREE_ALIGN_MIN_CHARS};
pub use phrase_range::subtitle_phrase_range_in;
pub use segment::{segment_lines, SegmentHit};
pub use segment_starts_with::segment_lines_starts_with;
pub use speaker_strip::resolve_speaker_strip;
pub use starts_with::StartsWithMatcher;
pub use typewriter::{TypewriterConfig, TypewriterMatcher};
pub use whole_text::WholeTextMatcher;

/// Outcome of a single matcher invocation on a detected subtitle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOutcome {
    /// The matcher resolved the detection to a pack subtitle entry.
    Match {
        /// Stable id of the matched entry.
        id: SubtitleId,
        /// Text of the matched entry (authoritative, pack-side).
        text: String,
    },
    /// The detection is a later page (or word-wrapped tail) of the entry that
    /// is **already playing** — not a new subtitle. The session pump must not
    /// start audio for it. Produced only by [`StartsWithMatcher`].
    Continuation {
        /// Stable id of the entry this detection continues.
        id: SubtitleId,
    },
    /// The matcher needs more data (used by [`TypewriterMatcher`] before a
    /// deadline or rival margin disambiguates).
    Pending,
    /// The matcher could not find a pack entry for the detection.
    NoMatch,
}

/// Single source of truth for what the session pump gets back per detection.
#[derive(Debug, Clone)]
pub struct MatchResult {
    /// Resolved / pending / no-match decision.
    pub outcome: MatchOutcome,
    /// Wall-clock milliseconds spent on the fuzzy comparison (cached lookups
    /// report `0.0`).
    pub fuzzy_ms: f64,
    /// Winning normalized Indel similarity (1.0 for exact or cached lookups).
    pub fuzzy_score: f64,
}

impl MatchResult {
    pub(crate) fn matched(id: SubtitleId, text: String, fuzzy_ms: f64, fuzzy_score: f64) -> Self {
        Self {
            outcome: MatchOutcome::Match { id, text },
            fuzzy_ms,
            fuzzy_score,
        }
    }

    pub(crate) fn no_match(fuzzy_ms: f64, fuzzy_score: f64) -> Self {
        Self {
            outcome: MatchOutcome::NoMatch,
            fuzzy_ms,
            fuzzy_score,
        }
    }

    pub(crate) fn pending(fuzzy_ms: f64) -> Self {
        Self {
            outcome: MatchOutcome::Pending,
            fuzzy_ms,
            fuzzy_score: 0.0,
        }
    }
}

/// Performance metadata about a single detection. Carried alongside a
/// [`MatchResult`] so the session pump can emit one truthful per-emit perf
/// log line even when the matcher defers the match until its deadline fires.
#[derive(Debug, Clone)]
pub struct FrameMeta {
    /// Detected subtitle text.
    pub text: String,
    /// Detector confidence in `[0.0, 1.0]`.
    pub confidence: f32,
    /// Name of the ROI that produced this detection.
    pub roi_name: Option<String>,
    /// Monotonic instant the frame that first recognized this detection was
    /// captured (set by the OCR provider).
    pub captured_at: Option<Instant>,
    /// Capture pipeline duration in milliseconds.
    pub capture_ms: f64,
    /// Preprocessing pipeline duration in milliseconds.
    pub preprocess_ms: f64,
    /// Signal-detection (color gate) duration in milliseconds.
    pub detect_ms: f64,
    /// OCR recognition duration in milliseconds.
    pub recognize_ms: f64,
    /// Stabilization wait in milliseconds, starting when the candidate's
    /// first recognition completed (after the stage costs above) and ending
    /// at emission. See [`DetectedSubtitle::debounce_ms`].
    pub debounce_ms: f64,
    /// Whether this was the first reading of a newly-appeared subtitle. See
    /// [`DetectedSubtitle::first_reading`].
    pub first_reading: bool,
    /// Tracked line identities retained across deferred matching.
    pub line_lifetimes: Vec<Arc<()>>,
}

impl From<&DetectedSubtitle> for FrameMeta {
    fn from(detected: &DetectedSubtitle) -> Self {
        Self {
            text: detected.text.clone(),
            confidence: detected.confidence,
            roi_name: detected.roi_name.clone(),
            captured_at: detected.captured_at,
            capture_ms: detected.capture_ms,
            preprocess_ms: detected.preprocess_ms,
            detect_ms: detected.detect_ms,
            recognize_ms: detected.recognize_ms,
            debounce_ms: detected.debounce_ms,
            first_reading: detected.first_reading,
            line_lifetimes: detected.line_lifetimes.clone(),
        }
    }
}

impl From<DetectedSubtitle> for FrameMeta {
    fn from(detected: DetectedSubtitle) -> Self {
        Self::from(&detected)
    }
}

impl From<FrameMeta> for DetectedSubtitle {
    fn from(meta: FrameMeta) -> Self {
        Self {
            text: meta.text,
            // The speaker-prefix strip is resolved against the pack *before*
            // the matcher runs, so anything the matcher hands back already
            // carries the settled reading — there is nothing left to undo.
            text_unstripped: None,
            // A deadline-fired reconstruction is a single settled line; the
            // per-line breakdown belongs to the frame that produced it and is
            // of no use once the matcher has already resolved the text.
            lines: Vec::new(),
            confidence: meta.confidence,
            roi_name: meta.roi_name,
            captured_at: meta.captured_at,
            // A deadline-fired match never crossed the provider→pump channel,
            // so there is no queue handoff to measure.
            emitted_at: None,
            capture_ms: meta.capture_ms,
            preprocess_ms: meta.preprocess_ms,
            detect_ms: meta.detect_ms,
            recognize_ms: meta.recognize_ms,
            debounce_ms: meta.debounce_ms,
            first_reading: meta.first_reading,
            line_lifetimes: meta.line_lifetimes,
        }
    }
}

/// Selected subtitle matcher for one session. Constructed once at session
/// start by [`build_matcher`] after the composition root resolves
/// `(source, settings, pack)` → [`MatchingMode`].
#[derive(Debug)]
pub enum Matcher {
    /// Character-exact matcher (after case/whitespace normalization).
    Exact,
    /// Fuzzy whole-text matcher with a per-call cache.
    WholeText(WholeTextMatcher),
    /// Fuzzy "starts with" matcher — fires when the detection begins with a
    /// pack line.
    StartsWith(StartsWithMatcher),
    /// Typewriter matcher that resolves growing detections by prefix scan.
    Typewriter(TypewriterMatcher),
}

impl Matcher {
    /// Runs a single detection through the active matcher. `now` is the
    /// session-supplied clock; it is forwarded to [`TypewriterMatcher`] only.
    pub fn on_text(
        &mut self,
        subtitles: &SubtitlesFile,
        detected: &DetectedSubtitle,
        now: Instant,
    ) -> MatchResult {
        match self {
            Self::Exact => whole_text::exact_match(subtitles, &detected.text),
            Self::WholeText(matcher) => matcher.on_text(subtitles, &detected.text),
            Self::StartsWith(matcher) => matcher.on_text(subtitles, &detected.text, now),
            Self::Typewriter(matcher) => matcher.on_text(subtitles, detected, now),
        }
    }

    /// Returns the next [`Instant`] the session pump should sleep until
    /// before calling [`Self::on_deadline`] — currently only the typewriter
    /// matcher has a deadline.
    #[must_use]
    pub fn poll_deadline(&self) -> Option<Instant> {
        match self {
            Self::Typewriter(matcher) => matcher.poll_deadline(),
            _ => None,
        }
    }

    /// Drives a typewriter-matcher deadline. Returns `Some((result, meta))`
    /// when the matcher finalizes a pending detection at `now`, otherwise
    /// `None`. Other matcher variants always return `None`.
    pub fn on_deadline(
        &mut self,
        subtitles: &SubtitlesFile,
        now: Instant,
    ) -> Option<(MatchResult, FrameMeta)> {
        match self {
            Self::Typewriter(matcher) => matcher.on_deadline(subtitles, now),
            _ => None,
        }
    }
}

/// Subtitle-matching strategy resolved for a single session start. Plain Rust
/// enum — not `Serialize`/`Deserialize`/`Type`; it only crosses the
/// `gr-tauri` → `gr-session` boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchingMode {
    /// Character-exact matcher (after case/whitespace normalization).
    #[default]
    Exact,
    /// Fuzzy whole-text matcher.
    WholeText,
    /// Fuzzy "starts with" matcher — fires when the detection begins with a
    /// pack line.
    StartsWith,
    /// Typewriter matcher that grows detections by prefix scan. Carries the
    /// session's base OCR capture interval, which sets how long a line must
    /// stop growing before it is finalized
    /// (see [`TypewriterConfig::for_capture_interval`]).
    Typewriter {
        /// Base OCR capture tick for this session.
        capture_interval: Duration,
    },
}

impl MatchingMode {
    /// Resolves an OCR session's matcher from the effective strategy and the
    /// effective base capture interval.
    #[must_use]
    pub fn for_ocr(strategy: MatchStrategy, capture_interval: Duration) -> Self {
        match strategy {
            MatchStrategy::WholeText => Self::WholeText,
            MatchStrategy::StartsWith => Self::StartsWith,
            MatchStrategy::Typewriter => Self::Typewriter { capture_interval },
        }
    }
}

impl From<HookMatchStrategy> for MatchingMode {
    fn from(strategy: HookMatchStrategy) -> Self {
        match strategy {
            HookMatchStrategy::Exact => Self::Exact,
            HookMatchStrategy::WholeText => Self::WholeText,
            HookMatchStrategy::StartsWith => Self::StartsWith,
        }
    }
}

/// Builds the [`Matcher`] for a session once the composition root has resolved
/// (source + pack overrides + global settings) → `MatchingMode`.
#[must_use]
pub fn build_matcher(mode: MatchingMode, threshold: f64) -> Matcher {
    match mode {
        MatchingMode::Exact => Matcher::Exact,
        MatchingMode::WholeText => Matcher::WholeText(WholeTextMatcher::new(threshold)),
        MatchingMode::StartsWith => Matcher::StartsWith(StartsWithMatcher::new(threshold)),
        MatchingMode::Typewriter { capture_interval } => {
            Matcher::Typewriter(TypewriterMatcher::with_config(
                TypewriterConfig::for_capture_interval(threshold, capture_interval),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn mode_selects_matcher() {
        assert!(matches!(
            build_matcher(MatchingMode::Exact, 0.85),
            Matcher::Exact
        ));
        assert!(matches!(
            build_matcher(MatchingMode::WholeText, 0.85),
            Matcher::WholeText(_)
        ));
        assert!(matches!(
            build_matcher(MatchingMode::StartsWith, 0.85),
            Matcher::StartsWith(_)
        ));
        assert!(matches!(
            build_matcher(
                MatchingMode::Typewriter {
                    capture_interval: Duration::from_millis(250)
                },
                0.85
            ),
            Matcher::Typewriter(_)
        ));
    }

    #[test]
    fn matching_mode_defaults_to_exact() {
        assert_eq!(MatchingMode::default(), MatchingMode::Exact);
    }

    #[test]
    fn match_strategy_resolves_ocr_matching_mode() {
        let tick = Duration::from_millis(300);
        assert_eq!(
            MatchingMode::for_ocr(MatchStrategy::WholeText, tick),
            MatchingMode::WholeText
        );
        assert_eq!(
            MatchingMode::for_ocr(MatchStrategy::StartsWith, tick),
            MatchingMode::StartsWith
        );
        assert_eq!(
            MatchingMode::for_ocr(MatchStrategy::Typewriter, tick),
            MatchingMode::Typewriter {
                capture_interval: tick
            }
        );
    }

    #[test]
    fn hook_match_strategy_into_matching_mode() {
        assert_eq!(
            MatchingMode::from(HookMatchStrategy::Exact),
            MatchingMode::Exact
        );
        assert_eq!(
            MatchingMode::from(HookMatchStrategy::WholeText),
            MatchingMode::WholeText
        );
        assert_eq!(
            MatchingMode::from(HookMatchStrategy::StartsWith),
            MatchingMode::StartsWith
        );
    }

    #[test]
    fn frame_meta_round_trips_detection() {
        let captured_at = Instant::now() - Duration::from_millis(20);
        let detected = DetectedSubtitle {
            text: "tekst".into(),
            text_unstripped: None,
            lines: Vec::new(),
            line_lifetimes: vec![Arc::new(())],
            confidence: 0.9,
            roi_name: Some("roi".into()),
            captured_at: Some(captured_at),
            emitted_at: None,
            capture_ms: 1.0,
            preprocess_ms: 2.0,
            detect_ms: 3.0,
            recognize_ms: 4.0,
            debounce_ms: 5.0,
            first_reading: false,
        };
        let restored = DetectedSubtitle::from(FrameMeta::from(&detected));
        assert_eq!(restored.text, detected.text);
        assert_eq!(restored.roi_name, detected.roi_name);
        assert_eq!(restored.captured_at, detected.captured_at);
        assert_eq!(restored.debounce_ms, detected.debounce_ms);
        // A deadline-fired reconstruction must not silently become a first
        // reading, or the session would replay the line it already played.
        assert_eq!(restored.first_reading, detected.first_reading);
        assert!(Arc::ptr_eq(
            &restored.line_lifetimes[0],
            &detected.line_lifetimes[0]
        ));
    }
}
