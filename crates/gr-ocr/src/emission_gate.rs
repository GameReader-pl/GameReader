//! Stage-8 emission gate. Per-ROI ring of the last `EMISSION_RING_CAP` emitted
//! subtitles. The gate suppresses duplicates inside the merge window
//! (`EMISSION_MERGE_WINDOW_MS`).

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub const EMISSION_RING_CAP: usize = 4;
pub const EMISSION_MERGE_WINDOW_MS: u64 = 2_000;

#[derive(Debug, Clone)]
struct RingEntry {
    /// Stored already lowercased so comparisons don't re-lowercase per call.
    text_lower: String,
    at_ms: u64,
}

#[derive(Debug, Default, Clone)]
pub struct EmissionGate {
    ring: HashMap<String, Vec<RingEntry>>,
    /// Dice/Indel similarity at or above which a new emission counts as a
    /// duplicate of a ring entry. Mirrors `OcrSettings::emission_similarity`.
    similarity_threshold: f64,
    typewriter: bool,
}

impl EmissionGate {
    #[must_use]
    pub fn new(similarity_threshold: f64, typewriter: bool) -> Self {
        Self {
            ring: HashMap::new(),
            similarity_threshold,
            typewriter,
        }
    }

    /// Returns `true` when the caller should emit `text` for `roi` — i.e. it is
    /// not a repeat of something already emitted inside the merge window. A
    /// ring entry counts as a duplicate only when it is the *same line* as
    /// `text` ([`crate::text_similarity::same_line`] — equal but for case and
    /// whitespace).
    ///
    /// The test is deliberately exact. This ring is the last stage that cannot
    /// see the pack, and every judgement it makes about two *different*
    /// readings being one utterance is a guess: a fuzzy compare folds together
    /// a line and the next one quoting it back (0.92 similar), and a
    /// leading-prefix rule folds together a partial read completing and the
    /// next subtitle growing out of the one before it. Both guesses drop a
    /// subtitle silently, and both are decidable one stage later, where the
    /// pack says which lines actually exist. So the ring now suppresses only
    /// what it can be sure of — the identical line, read again — and the
    /// session settles the rest by resolved subtitle id.
    pub fn maybe_emit(&mut self, roi: &str, text: &str) -> bool {
        let now = now_ms();
        let lower = text.to_lowercase();
        let threshold = self.similarity_threshold;
        let slot = if let Some(s) = self.ring.get_mut(roi) {
            s
        } else {
            self.ring.insert(roi.to_owned(), Vec::new());
            self.ring.get_mut(roi).expect("just inserted")
        };

        slot.retain(|e| now.saturating_sub(e.at_ms) <= EMISSION_MERGE_WINDOW_MS);

        if self.typewriter {
            for entry in slot.iter_mut() {
                if crate::text_similarity::is_prefix_extension(&entry.text_lower, &lower, threshold)
                {
                    entry.text_lower = lower;
                    entry.at_ms = now;
                    return true;
                }
            }
        }

        for entry in slot.iter() {
            if crate::text_similarity::same_line(&entry.text_lower, &lower) {
                return false;
            }
        }

        slot.push(RingEntry {
            text_lower: lower,
            at_ms: now,
        });
        if slot.len() > EMISSION_RING_CAP {
            let drop = slot.len() - EMISSION_RING_CAP;
            slot.drain(0..drop);
        }
        true
    }

    /// Wipe all state — used when a session is reset.
    pub fn clear(&mut self) {
        self.ring.clear();
    }

    pub(crate) fn clear_roi(&mut self, roi: &str) {
        self.ring.remove(roi);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    const THRESHOLD: f64 = 0.85;

    #[test]
    fn first_emission_passes() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello"));
    }

    #[test]
    fn exact_duplicate_inside_window_is_blocked() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello"));
        assert!(!g.maybe_emit("a", "Hello"));
    }

    #[test]
    fn case_insensitive_duplicate_blocked() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello"));
        assert!(!g.maybe_emit("a", "hello"));
    }

    #[test]
    fn a_leading_prefix_now_emits_for_the_pack_to_settle() {
        // "Hello worl" reads as a partial of "Hello world" — but so does the
        // logged RDR2 case, where the *next* subtitle reads as a growth of the
        // one before it. The ring cannot tell those apart, so it stops trying:
        // both go out, and the session collapses them when they resolve to the
        // same entry.
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello world"));
        assert!(g.maybe_emit("a", "Hello worl"));
    }

    #[test]
    fn short_leading_prefix_under_half_emits() {
        // "Hello" is a leading prefix of "Hello world" but only 5/11 (< 50 %),
        // so it is a distinct line and must emit.
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello world"));
        assert!(g.maybe_emit("a", "Hello"));
    }

    #[test]
    fn suffix_containment_emits() {
        // Regression: "Dobrze." is a suffix (not a leading prefix) of the
        // distinct line "Całkiem dobrze." — it must not be swallowed as a dup.
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("subtitle", "Dobrze."));
        assert!(g.maybe_emit("subtitle", "Całkiem dobrze."));
    }

    #[test]
    fn distinct_line_differing_only_in_punctuation_emits() {
        // RDR2: a line, then the next subtitle quoting it back. Indel
        // similarity is 0.92, so the ring's fuzzy test calls them the same
        // line and the second subtitle is never played. They are two separate
        // pack entries and both must emit.
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("subtitle", "Przymknij się, co?"));
        assert!(g.maybe_emit("subtitle", "„Przymknij się, co?”."));
    }

    #[test]
    fn a_noisy_re_read_is_no_longer_suppressed_by_the_ring_alone() {
        // Deliberate: the ring's test is exact. A near-miss re-read of a line
        // still on screen never reaches here — Stage 7's FSM absorbs it against
        // the line it currently holds, with the same metric and threshold. Only
        // the FSM can tell "same pixels, noisy read" from "next subtitle", so
        // it owns that call and the ring does not second-guess it.
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Wszystko w porządku?"));
        assert!(g.maybe_emit("a", "Wszystko w porzadku?"));
    }

    #[test]
    fn whitespace_variant_of_the_same_line_is_still_blocked() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Przymknij się, co?"));
        assert!(!g.maybe_emit("a", "  Przymknij   się,  co?  "));
    }

    #[test]
    fn per_roi_isolation() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello"));
        assert!(g.maybe_emit("b", "Hello"));
    }

    #[test]
    fn merge_window_elapses() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello"));
        sleep(Duration::from_millis(EMISSION_MERGE_WINDOW_MS + 50));
        assert!(g.maybe_emit("a", "Hello"));
    }

    fn typewriter_gate() -> EmissionGate {
        EmissionGate::new(THRESHOLD, true)
    }

    #[test]
    fn typewriter_extension_passes_and_updates_ring() {
        let mut g = typewriter_gate();
        assert!(g.maybe_emit("a", "Hello"));
        assert!(g.maybe_emit("a", "Hello world, fri"));
        assert!(g.maybe_emit("a", "Hello world, friend"));
    }

    #[test]
    fn typewriter_repeat_after_extension_is_suppressed() {
        let mut g = typewriter_gate();
        assert!(g.maybe_emit("a", "Hello"));
        assert!(g.maybe_emit("a", "Hello world"));
        assert!(!g.maybe_emit("a", "Hello world"));
    }

    #[test]
    fn typewriter_unrelated_emits_normally() {
        let mut g = typewriter_gate();
        assert!(g.maybe_emit("a", "Hello"));
        assert!(g.maybe_emit("a", "Hello world"));
        assert!(g.maybe_emit("a", "Goodbye"));
    }

    #[test]
    fn typewriter_off_short_prefix_still_emits() {
        let mut g = EmissionGate::new(THRESHOLD, false);
        assert!(g.maybe_emit("a", "Hello world"));
        assert!(g.maybe_emit("a", "Hello"));
    }
}
