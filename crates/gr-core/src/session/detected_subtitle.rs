use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use specta::Type;

/// A raw subtitle detection emitted by a provider, before matching to a pack entry.
///
/// `roi_name` is populated by per-ROI providers (the OCR pipeline) and left
/// `None` for global sources; existing call sites construct with `None`.
///
/// `captured_at` is the monotonic instant the frame that **first recognized
/// this emitted candidate** was captured, set only by the OCR provider (which
/// threads it forward from the capture task). Re-recognizing the same
/// still-pending candidate does not move it; a replacement candidate, a clear,
/// or an unreadable frame starts a new anchor. It is the left edge of the
/// session's end-to-end `e2e_ms`, so that metric includes the candidate's OCR
/// compute and the provider's debounce wait, not just the tick that emitted it.
/// HOOK and dev-injection sources leave it `None` (they have no capture
/// pipeline), so the pump reports `e2e_ms = 0.0` for those. It is an in-process
/// only field: `Instant` is not serializable, so it is skipped for
/// `Serialize`/`Deserialize` and hidden from the exported TypeScript type
/// (`#[specta(skip)]`) — the value never crosses a Tauri boundary.
///
/// `emitted_at` is the monotonic instant the provider handed this detection to
/// the session, set by the OCR provider immediately before `sink.emit`. The
/// pump uses it as the start of `pump_queue_ms`, so that metric measures only
/// the provider→pump handoff and does not double-count OCR compute or debounce
/// already covered by the `captured_at`→`emitted_at` span. `None` for
/// HOOK/dev-injection (no provider timestamps) and for a deadline-fired
/// typewriter reconstruction (it never crossed the channel), which keeps their
/// `pump_queue_ms` at `0.0`; in-process only like `captured_at`.
///
/// `capture_ms`/`preprocess_ms`/`detect_ms`/`recognize_ms` are the OCR-side
/// stage costs for the tick that recognized this text, filled in only by the
/// OCR provider (`0.0` for HOOK/dev-injection, same "not applicable"
/// convention as `captured_at`/`e2e_ms`). For a joined ROI they come from the
/// candidate's first recognizing tick; for a tracked multi-line run they come
/// from the same first-recognition tick as `captured_at` — the run's earliest
/// pending occurrence, not the later tick that confirmed or flushed it.
/// `debounce_ms` is the stabilization wait **after that recognition
/// completed** through the provider's emission stamp. It is disjoint from the
/// stage costs above: `captured_at + stage costs` lands at recognition
/// completion, then `debounce_ms` runs to emission. The session's `e2e_ms`
/// spans the whole interval, so it covers both without double-counting. The
/// session pump folds all of these into its single per-emit perf log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DetectedSubtitle {
    /// Detected subtitle text, after the OCR provider's per-line gates —
    /// including the speaker-prefix strip when the ROI enables it.
    pub text: String,
    /// The same detection **without** the speaker-label rules applied, set
    /// only when one actually fired (an inline `Name:` / `[Name]` / custom
    /// pattern, or a name printed on its own line above the dialogue).
    ///
    /// Those rules are heuristics and cannot tell a speaker label
    /// from a short opening clause with certainty. Carrying the pre-strip text
    /// lets the session ask the pack which reading it recognises, instead of
    /// committing to the guess — see `gr_core::resolve_speaker_strip`.
    #[serde(default)]
    pub text_unstripped: Option<String>,
    /// The individual visual lines this detection was built from, in reading
    /// order (top to bottom).
    ///
    /// Populated only by an ROI that opted into
    /// [`crate::MultiLineTracking`]; **empty for every other source**, which
    /// means "no breakdown available — match `text` as a whole". A non-empty
    /// value lets the session pump fall back to segmenting the detection
    /// against the pack when the joined `text` matches nothing, so two
    /// speakers' lines detected in the same frame each resolve to their own
    /// clip. `text` always remains the join of these lines.
    #[serde(default)]
    pub lines: Vec<String>,
    /// In-process identities of tracked visual lines, parallel to the lines.
    ///
    /// Each tracker owns an Arc until the line is forgotten. Consumers compare
    /// allocation identity with Arc::ptr_eq, never the unit value. Cloning a
    /// detection preserves identity across movement, OCR re-readings and delayed
    /// matches. Empty for sources without individual line tracking.
    #[serde(skip)]
    #[specta(skip)]
    pub line_lifetimes: Vec<Arc<()>>,
    /// Detector confidence in `[0.0, 1.0]`.
    pub confidence: f32,
    /// Name of the ROI that produced this detection.
    #[serde(default)]
    pub roi_name: Option<String>,
    /// Monotonic instant the frame that first recognized this candidate was
    /// captured (OCR provider only).
    #[serde(skip)]
    #[specta(skip)]
    pub captured_at: Option<Instant>,
    /// Monotonic instant the provider emitted this detection (OCR provider
    /// only). The pump measures its queue wait from here.
    #[serde(skip)]
    #[specta(skip)]
    pub emitted_at: Option<Instant>,
    /// Capture pipeline duration in milliseconds.
    #[serde(default)]
    pub capture_ms: f64,
    /// Preprocessing pipeline duration in milliseconds.
    #[serde(default)]
    pub preprocess_ms: f64,
    /// Signal-detection (color gate) duration in milliseconds.
    #[serde(default)]
    pub detect_ms: f64,
    /// OCR recognition duration in milliseconds.
    #[serde(default)]
    pub recognize_ms: f64,
    /// Stabilization wait in milliseconds, starting when the emitted
    /// candidate's first recognition completed and ending at emission.
    ///
    /// Disjoint from the four OCR stage fields: those end at recognition
    /// completion, this begins there. A re-read of the same pending candidate
    /// does not reset it; a replacement/clear starts a new occurrence.
    #[serde(default)]
    pub debounce_ms: f64,
    /// Whether this is the **first** reading of a newly-appeared subtitle, as
    /// opposed to a re-reading of one the provider is already showing.
    ///
    /// A provider republishes a subtitle whenever its reading changes, because
    /// it cannot tell recognition noise (`łeb` read as `leb` on one frame) from
    /// the next subtitle replacing the current one — the two look identical at
    /// that layer, and guessing wrong either loses a line or plays one twice.
    /// It *can* tell whether the region has been showing this line all along,
    /// which is the fact the session actually needs: a re-reading may only play
    /// if it resolves to a **different** pack entry than the one already
    /// playing, while a first reading always plays.
    ///
    /// Defaults to `true`, so sources that publish one detection per utterance
    /// (HOOK, dev injection) are unaffected.
    #[serde(default = "first_reading_default")]
    pub first_reading: bool,
}

fn first_reading_default() -> bool {
    true
}

impl DetectedSubtitle {
    /// Builds a detection with `text` + `confidence`; every optional field
    /// defaults to `None` / `0.0`. Older call sites (HOOK provider, dev
    /// injection) use this constructor — `captured_at`/`emitted_at` and the
    /// per-stage timing fields stay `None`/`0.0` because those sources have no
    /// capture pipeline, which is also what keeps their `e2e_ms` and
    /// `pump_queue_ms` at `0.0`.
    pub fn new(text: String, confidence: f32) -> Self {
        Self {
            text,
            text_unstripped: None,
            lines: Vec::new(),
            line_lifetimes: Vec::new(),
            confidence,
            roi_name: None,
            captured_at: None,
            emitted_at: None,
            capture_ms: 0.0,
            preprocess_ms: 0.0,
            detect_ms: 0.0,
            recognize_ms: 0.0,
            debounce_ms: 0.0,
            first_reading: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_has_no_line_breakdown() {
        // HOOK and dev-injection sources must keep taking the plain
        // whole-text pump path.
        assert!(DetectedSubtitle::new("hello".to_owned(), 1.0)
            .lines
            .is_empty());
    }

    #[test]
    fn new_keeps_hook_timings_not_applicable() {
        // HOOK has no capture pipeline: every timing anchor and stage stays at
        // its default, which is what the pump's log relies on to report
        // `e2e_ms`/`pump_queue_ms` as not-applicable rather than as a fake zero
        // latency measurement.
        let detected = DetectedSubtitle::new("hello".to_owned(), 1.0);
        assert!(detected.captured_at.is_none());
        assert!(detected.emitted_at.is_none());
        assert_eq!(
            (
                detected.capture_ms,
                detected.preprocess_ms,
                detected.detect_ms,
                detected.recognize_ms,
                detected.debounce_ms
            ),
            (0.0, 0.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn lines_default_when_absent_from_json() {
        let json = r#"{"text":"hello","confidence":1.0}"#;
        let d: DetectedSubtitle = serde_json::from_str(json).unwrap();
        assert!(d.lines.is_empty());
    }

    #[test]
    fn lines_round_trip_through_json() {
        let mut d = DetectedSubtitle::new("a b".to_owned(), 0.9);
        d.lines = vec!["a".to_owned(), "b".to_owned()];
        let back: DetectedSubtitle =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back.lines, ["a", "b"]);
    }
}
