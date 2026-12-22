use std::sync::{Arc, Weak};

use super::partial_progress::PartialProgress;
use gr_core::{DetectedSubtitle, SegmentHit, SubtitleId};
use std::time::Instant;

// Multi-line playback follows tracker lifetimes, not the last clip globally.
// Weak references release history when the tracker forgets a line, without a
// second timer that could disagree with the configured forget window.
#[derive(Debug, Default)]
pub(super) struct RecentPlay {
    last: Option<SubtitleId>,
    lines: Vec<(Weak<()>, SubtitleId)>,
    partial: PartialProgress,
}

impl RecentPlay {
    /// The playing utterance that owns `detected`, if the pack's stateless
    /// resolution (`hit`) picked a different entry. See [`PartialProgress::claim`].
    pub(super) fn claimed_by_playing(
        &mut self,
        detected: &DetectedSubtitle,
        hit: &SegmentHit,
        now: Instant,
    ) -> Option<SubtitleId> {
        let (last, lines) = (&self.last, &self.lines);
        let id = self
            .partial
            .claim(detected, hit, now, |id| replayed(last, lines, detected, id))?;
        self.remember_lines(detected, &id);
        Some(id)
    }

    pub(super) fn continues_partial(
        &mut self,
        detected: &DetectedSubtitle,
        hit: &SegmentHit,
        now: Instant,
    ) -> bool {
        let replay = self.is_replay(detected, &hit.id);
        let continuation = self.partial.observe(detected, hit, now, replay);
        if continuation {
            self.remember_lines(detected, &hit.id);
        }
        continuation
    }

    pub(super) fn is_replay(&self, detected: &DetectedSubtitle, id: &SubtitleId) -> bool {
        replayed(&self.last, &self.lines, detected, id)
    }

    pub(super) fn record(&mut self, detected: &DetectedSubtitle, id: SubtitleId) {
        self.remember_lines(detected, &id);
        self.last = Some(id);
    }

    pub(super) fn remember_lines(&mut self, detected: &DetectedSubtitle, id: &SubtitleId) {
        self.lines
            .retain(|(lifetime, _)| lifetime.strong_count() > 0);
        for lifetime in &detected.line_lifetimes {
            let key = Arc::downgrade(lifetime);
            // OCR can alternate between entries (for example a quote-back
            // differing only in punctuation). Keep every resolved entry for
            // this lifetime so A -> B -> A cannot replay A or erase B.
            if !self
                .lines
                .iter()
                .any(|(known, played)| known.ptr_eq(&key) && played == id)
            {
                self.lines.push((key, id.clone()));
            }
        }
    }
}

type LineHistory = [(Weak<()>, SubtitleId)];

fn replayed(
    last: &Option<SubtitleId>,
    lines: &LineHistory,
    detected: &DetectedSubtitle,
    id: &SubtitleId,
) -> bool {
    if detected.line_lifetimes.is_empty() {
        return !detected.first_reading && last.as_ref() == Some(id);
    }
    // The pack resolved this detection to one utterance. A known fragment
    // anchors it even if the detector split off another box. Separately
    // resolved speaker replies are checked separately.
    detected.line_lifetimes.iter().any(|lifetime| {
        let key = Arc::downgrade(lifetime);
        lines
            .iter()
            .any(|(known, played)| known.ptr_eq(&key) && played == id)
    })
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn forgotten_lifetimes_do_not_accumulate_in_playback_history() {
        let mut recent = RecentPlay::default();
        for _ in 0..100 {
            let detection = DetectedSubtitle {
                line_lifetimes: vec![Arc::new(())],
                ..reading("same text", true)
            };
            recent.record(&detection, id("a"));
        }
        assert_eq!(recent.lines.len(), 1);
    }

    fn id(s: &str) -> SubtitleId {
        SubtitleId::new(s)
    }

    fn reading(text: &str, first_reading: bool) -> DetectedSubtitle {
        DetectedSubtitle {
            first_reading,
            ..DetectedSubtitle::new(text.to_owned(), 0.9)
        }
    }

    #[test]
    fn a_re_reading_of_the_playing_subtitle_is_a_replay() {
        // The logged case: one line on screen ~15 s while recognition flickers
        // between "łeb" and "leb". Every flicker republishes and resolves to
        // the same entry, and none of them may play again.
        let mut recent = RecentPlay::default();
        recent.record(&reading("", true), id("subtitle_140001"));
        assert!(recent.is_replay(
            &reading("to urwę ci łeb... Zrozumiano?", false),
            &id("subtitle_140001")
        ));
        assert!(recent.is_replay(
            &reading("to urwę ci leb... Zrozumiano?", false),
            &id("subtitle_140001")
        ));
    }

    #[test]
    fn a_re_reading_that_resolves_elsewhere_still_plays() {
        // The RDR2 quote-back: the region never blanked, so this is not a first
        // reading — but it resolved to a different entry, so it is a real line.
        let mut recent = RecentPlay::default();
        recent.record(&reading("", true), id("subtitle_133910"));
        assert!(!recent.is_replay(
            &reading("Przymknij się, co?\".", false),
            &id("subtitle_133911")
        ));
    }

    #[test]
    fn a_newly_appeared_subtitle_always_plays() {
        // The line left the screen and came back: a first reading, so it plays
        // even though it resolves to the entry that played last.
        let mut recent = RecentPlay::default();
        recent.record(&reading("", true), id("subtitle_140001"));
        assert!(!recent.is_replay(&reading("Tak.", true), &id("subtitle_140001")));
    }

    #[test]
    fn nothing_played_yet_is_never_a_replay() {
        let recent = RecentPlay::default();
        assert!(!recent.is_replay(&reading("cokolwiek", false), &id("subtitle_000001")));
    }

    #[test]
    fn sources_without_a_breakdown_default_to_first_reading() {
        // HOOK and dev injection publish one detection per utterance and never
        // set the flag; they must keep playing every one.
        let mut recent = RecentPlay::default();
        recent.record(&reading("", true), id("subtitle_000001"));
        let hook = DetectedSubtitle::new("Ich czas".to_owned(), 1.0);
        assert!(!recent.is_replay(&hook, &id("subtitle_000001")));
    }
}
