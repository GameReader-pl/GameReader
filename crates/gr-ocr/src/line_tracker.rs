//! Per-ROI multi-line tracking — the alternative to Stage 7's joined-text FSM
//! for a region that shows several speakers' lines at once.
//!
//! The FSM treats an ROI as carrying **one** subtitle: every kept line is
//! joined and the result is compared against the previous frame's join. That is
//! right for a region with one line at a time, but when a second speaker's line
//! appears the join changes wholesale, so the line already on screen looks new
//! again and the combined text matches nothing in the pack.
//!
//! This tracker instead follows each line individually across frames, matching
//! **by text similarity rather than by position** — the on-screen set reorders
//! constantly as lines come and go, so an index-based tracker would replay a
//! line every time it moved. A line is emitted once when it first settles, held
//! silently for as long as it stays on screen, and forgotten only after it has
//! been absent for `forget_frames`, which is what lets a genuinely repeated
//! line play again while OCR flicker does not.

use std::sync::Arc;
use std::time::Instant;

use gr_core::MultiLineTracking;

use crate::recognition_timing::RecognitionTiming;
use crate::text_similarity::{same_line, similarity_gte_chars};
use crate::types::OcrTextLine;

mod claim;
mod emission;
mod pending_short;
mod short_reading;
use claim::claim;
use emission::collect_runs;

/// Hard ceiling on tracked lines per ROI. A subtitle region shows a handful of
/// lines; anything beyond this is a mis-drawn ROI capturing a wall of HUD text,
/// and the tracker must stay bounded regardless.
pub const MAX_TRACKED_LINES: usize = 16;

/// One run of newly-settled lines with visible re-reading context, in reading
/// order. Always non-empty.
///
/// A run is contiguous on screen, which is what makes it a plausible single
/// utterance: the pack decides whether it really is one (see
/// [`gr_core::segment_lines`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedEmission {
    /// The lines of this run, top to bottom.
    pub lines: Vec<OcrTextLine>,
    /// `false` when some line in this run has already been emitted under a
    /// different reading — i.e. the region has been showing it and the text
    /// merely changed. Carried to the session as
    /// [`gr_core::DetectedSubtitle::first_reading`], which is what lets it
    /// suppress a re-reading without a timer.
    pub first_reading: bool,
    /// Allocation identities of the visual lines, in the same order as `lines`.
    pub line_lifetimes: Vec<Arc<()>>,
    /// Monotonic capture instant of the first recognition tick of the line(s)
    /// this run is publishing — the left edge of the session's `e2e_ms` for
    /// this emission. Always equal to [`Self::timing`]'s `captured_at`.
    ///
    /// It is the earliest first-seen capture among the run's not-yet-published
    /// lines, so a run carrying a long-published companion anchors at the new
    /// line rather than inheriting the companion's much older timing. A changed
    /// reading of an already-published line starts a fresh anchor at the tick
    /// that read it; re-reading the same still-pending candidate keeps the
    /// original one.
    pub first_seen: Instant,
    /// The full recognition-tick packet belonging to [`Self::first_seen`]:
    /// the same tick's OCR stage costs and the instant its recognition
    /// completed, so the session's `debounce_ms` starts after those stages
    /// instead of overlapping them.
    ///
    /// A confirmation frame or a pending-short flush therefore reports the
    /// original recognizing tick, not the later tick that merely confirmed or
    /// replaced the caption.
    pub timing: RecognitionTiming,
}

#[derive(Debug, Clone)]
struct TrackedLine {
    lifetime: Arc<()>,
    // Lines held or emitted together must remain a complete candidate when one
    // reading changes. This is context, not playback identity: the pack may
    // segment a run into separate speakers, each retaining its own lifetime.
    emission_group: Option<Arc<()>>,
    line: OcrTextLine,
    /// Lowercased `line.text`, kept so the per-frame compares don't re-lower.
    text_lower: String,
    /// Lowercased `line.text` as a `Vec<char>`, kept so per-frame similarity
    /// compares don't re-collect chars. Pairs with `text_lower`; both are
    /// mutated together.
    text_lower_chars: Vec<char>,
    // One preceding distinct reading, retained only across direct similarity
    // matches. A single damaged frame must not erase a usable reference.
    previous_text_lower_chars: Vec<char>,
    /// Consecutive frames this line has been present.
    seen: u8,
    /// Consecutive frames this line has been absent.
    missing: u8,
    /// Whether this line has already been emitted during its current
    /// on-screen lifetime.
    emitted: bool,
    /// Whether this slot has *ever* gone out during its current on-screen
    /// lifetime. Unlike `emitted` it is not cleared when the reading changes,
    /// so it distinguishes "the region is still showing this line and the text
    /// moved under us" from "a line just appeared". Dropped with the slot once
    /// the line is forgotten, so a genuine repeat later starts fresh.
    published: bool,
    /// Recognition-tick packet of the reading this slot is currently
    /// publishing: its `captured_at` is the first-seen capture, the stage
    /// costs belong to that same tick, and `recognized_at` marks where its
    /// recognition completed. Set when the line first appears and again when a
    /// changed reading starts a new emission candidate after the previous
    /// reading was published; unchanged while the same pending candidate is
    /// merely re-read or confirmed.
    timing: RecognitionTiming,
    /// Reading position in the most recent frame that contained it.
    order: usize,
}

/// Earliest first-recognition packet among the run's not-yet-emitted lines —
/// the occurrence the emitted candidate started at, with the stage costs and
/// recognition completion of that same tick. Falls back to an unmeasured
/// packet at `now` for a run that carries only already-emitted context
/// (defensive; the run grouping always includes at least one pending line).
fn emission_start<'a>(
    lines: impl Iterator<Item = &'a TrackedLine>,
    now: Instant,
) -> (Instant, RecognitionTiming) {
    lines
        .filter(|line| !line.emitted)
        .min_by_key(|line| line.timing.captured_at)
        .map(|line| (line.timing.captured_at, line.timing))
        .unwrap_or_else(|| (now, RecognitionTiming::unmeasured(now)))
}

/// Tracks the lines of a single ROI across frames.
#[derive(Debug, Clone)]
pub struct RoiLineTracker {
    lines: Vec<TrackedLine>,
    /// Reading position of each tracked line in the current frame, parallel
    /// to `lines`. Reused across frames (`.clear()`ed at the top of `observe`,
    /// not reallocated) so the per-frame cost is the post-warm capacity, not
    /// a fresh `Vec`.
    present_scratch: Vec<Option<usize>>,
    /// `true` for each tracked line claimed by some incoming line in the
    /// current frame. Same lifetime policy as `present_scratch`.
    claimed_scratch: Vec<bool>,
    config: MultiLineTracking,
    similarity_threshold: f64,
}

impl RoiLineTracker {
    /// `similarity_threshold` is `OcrSettings::emission_similarity` — the same
    /// value the FSM and the emission ring use, so "is this the same line?"
    /// means one thing across the whole pipeline.
    #[must_use]
    pub fn new(config: MultiLineTracking, similarity_threshold: f64) -> Self {
        Self {
            lines: Vec::new(),
            present_scratch: Vec::new(),
            claimed_scratch: Vec::new(),
            config,
            similarity_threshold,
        }
    }

    /// Feed one frame's kept lines (already gate-filtered, in reading order)
    /// and return the runs that just became ready to emit.
    ///
    /// An empty `frame` is the "nothing on screen" feed that ages every tracked
    /// line towards being forgotten. Uses [`Instant::now`] as the frame's
    /// capture instant; the live inference task calls [`Self::observe_at`] with
    /// the capture task's monotonic instant instead.
    pub fn observe(&mut self, frame: &[OcrTextLine]) -> Vec<TrackedEmission> {
        self.observe_at(frame, Instant::now())
    }

    /// [`Self::observe`] with an explicit monotonic capture instant, so each
    /// emitted run can anchor the session's end-to-end latency at the frame
    /// that first recognized it. Callers with measured stage costs use
    /// [`Self::observe_with_timing`] instead.
    pub fn observe_at(
        &mut self,
        frame: &[OcrTextLine],
        captured_at: Instant,
    ) -> Vec<TrackedEmission> {
        self.observe_with_timing(frame, RecognitionTiming::unmeasured(captured_at))
    }

    /// [`Self::observe`] with the full recognition-tick packet for this frame.
    ///
    /// A line that starts a new candidate stores the packet. A re-read of the
    /// same pending candidate, including the extra capture that confirms a
    /// short line, keeps the original packet so the emitted stages, capture
    /// anchor and debounce window all describe the tick that first recognized
    /// the caption. Lines flushed because they disappeared or were replaced
    /// carry their own stored packet, independent of any later ROI-wide cache.
    pub fn observe_with_timing(
        &mut self,
        frame: &[OcrTextLine],
        timing: RecognitionTiming,
    ) -> Vec<TrackedEmission> {
        let captured_at = timing.captured_at;
        let mut pending = pending_short::before_frame(
            &mut self.lines,
            frame,
            self.similarity_threshold,
            self.config.coalesce_frames,
            captured_at,
        );
        self.claimed_scratch.clear();
        self.claimed_scratch.resize(self.lines.len(), false);
        // Reading position of each tracked line in *this* frame, or `None` when
        // it is absent. Drives both the emission grouping and the final sort.
        self.present_scratch.clear();
        self.present_scratch.resize(self.lines.len(), None);

        // Reserve exact matches for the whole frame before fuzzy matching.
        // Otherwise an earlier similar line can steal a later line's identity.
        for (order, incoming) in frame.iter().enumerate() {
            if incoming.text.trim().is_empty() {
                continue;
            }
            let exact = self
                .lines
                .iter()
                .enumerate()
                .filter(|(idx, tracked)| {
                    self.present_scratch[*idx].is_none()
                        && same_line(&tracked.text_lower, &incoming.text)
                })
                .min_by_key(|(_, tracked)| tracked.missing)
                .map(|(idx, _)| idx);
            if let Some(idx) = exact {
                self.present_scratch[idx] = Some(order);
            }
        }

        for (order, incoming) in frame.iter().enumerate() {
            if incoming.text.trim().is_empty() {
                continue;
            }
            let lower = incoming.text.to_lowercase();
            let lower_chars: Vec<char> = lower.chars().collect();
            // Split borrows so `claim` can read `self.lines` while the caller
            // still holds `&mut self.lines` for the per-claim update below.
            // `claimed`/`present` slices are taken off the underlying Vecs
            // here; new-line pushes on the `None` branch go through the Vecs
            // and are not visible to the slice, which is correct because the
            // slice still represents the original `self.lines.len()`.
            let threshold = self.similarity_threshold;
            let lines_snapshot = self.lines.as_slice();
            let claimed_len = self.claimed_scratch.len();
            let present_len = self.present_scratch.len();
            let reserved = self
                .present_scratch
                .iter()
                .position(|&slot| slot == Some(order));
            let (claimed_hit, present_hit) = match reserved.or_else(|| {
                claim(
                    lines_snapshot,
                    incoming,
                    &lower_chars,
                    &self.claimed_scratch,
                    &self.present_scratch,
                    threshold,
                )
            }) {
                Some(idx) => (Some(idx), Some(self.present_scratch[idx])),
                None => (None, None),
            };
            // The borrow of `self.lines` ended with `claim`. Re-establish
            // mutable borrows for the per-hit update below.
            let _ = (claimed_len, present_len, lines_snapshot);
            if let Some(idx) = claimed_hit {
                self.claimed_scratch[idx] = true;
                self.present_scratch[idx] = Some(order);
                let tracked = &mut self.lines[idx];
                let reading_changed = !same_line(&tracked.text_lower, &lower);
                // A changed reading of an already-published line begins a new
                // emission candidate, so its e2e anchor moves to this tick. A
                // still-pending candidate (not yet published, or already
                // waiting to re-emit) keeps its first-recognition anchor even
                // when OCR re-reads it with a noisy variant.
                let starts_new_candidate = reading_changed && tracked.published && tracked.emitted;
                let repeated = reading_changed
                    && tracked.missing == 0
                    && short_reading::repeated_glyphs(&tracked.line, incoming, threshold);
                if repeated && incoming.confidence <= tracked.line.confidence {
                    tracing::trace!(previous = %tracked.line.text, reading = %incoming.text,
                        previous_confidence = tracked.line.confidence, confidence = incoming.confidence,
                        "weaker short OCR glyph variant retains the confirmed caption");
                    tracked.seen = tracked.seen.saturating_add(1);
                    tracked.missing = 0;
                    tracked.order = order;
                    continue;
                }
                // Once a slot has been emitted, a *changed* reading of it
                // has to go out again. Whether the change is recognition
                // noise or genuinely the next subtitle is not something a
                // similarity threshold can settle — the two are the same
                // shape ("Przymknij się, co?" then the next line quoting it
                // back reads as a two-character growth). Only the pack knows
                // which lines exist, so the reading is re-emitted and the
                // session decides, suppressing it if it resolves to the clip
                // already playing. An unchanged reading stays silent.
                if tracked.emitted && reading_changed {
                    tracked.emitted = false;
                    // Re-run the coalesce window so a line still settling
                    // is not re-emitted once per frame while it changes.
                    tracked.seen = 0;
                }
                if reading_changed {
                    if starts_new_candidate {
                        // A fresh occurrence after the previous one was
                        // published: anchor and stage costs both move to this
                        // tick. A still-pending candidate keeps its packet.
                        tracked.timing = timing;
                    }
                    tracked.previous_text_lower_chars = if tracked.missing == 0
                        && similarity_gte_chars(&tracked.text_lower_chars, &lower_chars, threshold)
                    {
                        std::mem::take(&mut tracked.text_lower_chars)
                    } else {
                        Vec::new()
                    };
                }
                tracked.line = incoming.clone();
                tracked.text_lower = lower;
                tracked.text_lower_chars = lower_chars;
                tracked.seen = tracked.seen.saturating_add(1);
                tracked.missing = 0;
                tracked.order = order;
                let _ = present_hit;
            } else {
                self.lines.push(TrackedLine {
                    lifetime: Arc::new(()),
                    emission_group: None,
                    line: incoming.clone(),
                    text_lower: lower.clone(),
                    text_lower_chars: lower_chars,
                    previous_text_lower_chars: Vec::new(),
                    seen: 1,
                    missing: 0,
                    emitted: false,
                    published: false,
                    timing,
                    order,
                });
                self.claimed_scratch.push(true);
                self.present_scratch.push(Some(order));
            }
        }

        for (idx, tracked) in self.lines.iter_mut().enumerate() {
            if !self.claimed_scratch[idx] {
                tracked.missing = tracked.missing.saturating_add(1);
                tracked.seen = 0;
            }
        }

        // A line absent for longer than the grace window is genuinely gone; the
        // same text arriving later is a new line and plays again. `present` is
        // parallel to `lines`, so both are rebuilt from one filtered pass —
        // keeping them in lockstep is what makes the run grouping below sound.
        //
        // Done in place: walk forward, keep the prefix of elements still
        // within the grace window, then truncate. Avoids the `unzip` rebuild
        // that freed the existing allocation only to reallocate two fresh
        // `Vec`s per frame.
        let forget = self.config.forget_frames;
        let mut keep = 0usize;
        for i in 0..self.lines.len() {
            if self.lines[i].missing <= forget {
                if keep != i {
                    self.lines.swap(keep, i);
                    self.present_scratch[keep] = self.present_scratch[i];
                }
                keep += 1;
            }
        }
        self.lines.truncate(keep);
        self.present_scratch.truncate(keep);
        self.enforce_cap();

        // `present_scratch` is read-only in `collect_runs`; `self.lines` is
        // `&mut` there. The borrow checker rejects `self.method(&self.field)`
        // when the method takes `&mut self`, so call the free function form
        // with explicit slice borrows.
        let present: &[Option<usize>] = self.present_scratch.as_slice();
        pending.extend(pending_short::disappeared(
            &mut self.lines,
            self.config.coalesce_frames,
            captured_at,
        ));
        pending.extend(collect_runs(
            &mut self.lines,
            present,
            self.config.coalesce_frames,
            captured_at,
        ));
        pending
    }

    /// Keep the state bounded by dropping the lines that have been off screen
    /// longest — a tracked line that is still visible is never sacrificed.
    fn enforce_cap(&mut self) {
        while self.lines.len() > MAX_TRACKED_LINES {
            let victim = self
                .lines
                .iter()
                .enumerate()
                .max_by_key(|(_, l)| l.missing)
                .map(|(idx, _)| idx)
                .expect("non-empty above the cap");
            self.lines.remove(victim);
            self.present_scratch.remove(victim);
        }
    }

    /// Drop all state — used when the session or preset resets.
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Number of lines currently tracked. Diagnostics and tests only.
    #[must_use]
    pub fn tracked_len(&self) -> usize {
        self.lines.len()
    }

    /// Lines present on screen that have already been emitted — the work the
    /// tracker is saving compared to re-emitting the whole region every frame.
    #[must_use]
    pub fn held_len(&self) -> usize {
        self.lines
            .iter()
            .filter(|l| l.emitted && l.missing == 0)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THRESHOLD: f64 = 0.85;

    mod awaiting_confirmation;
    mod reading_drift;
    mod reread_context;

    fn cfg(coalesce_frames: u8, forget_frames: u8) -> MultiLineTracking {
        MultiLineTracking {
            coalesce_frames,
            forget_frames,
        }
    }

    /// Default-shaped tracker with coalescing off, so most tests read as one
    /// frame in → one decision out.
    fn tracker() -> RoiLineTracker {
        RoiLineTracker::new(cfg(0, 5), THRESHOLD)
    }

    fn line(text: &str) -> OcrTextLine {
        OcrTextLine::new(text, 0.9)
    }

    fn frame(texts: &[&str]) -> Vec<OcrTextLine> {
        texts.iter().map(|t| line(t)).collect()
    }

    /// Flatten emissions to `[["a","b"], ["c"]]` so a test asserts both the
    /// runs and their grouping in one readable value.
    fn runs(emissions: &[TrackedEmission]) -> Vec<Vec<&str>> {
        emissions
            .iter()
            .map(|e| e.lines.iter().map(|l| l.text.as_str()).collect())
            .collect()
    }

    const A: &str = "Proszę, no! Proszę, niech ktoś okaże hojność.";
    const B: &str = "Wszystko w porządku?";
    const C: &str = "Hej, co to za gość się na nas gapi?";
    const D: &str = "Tak, tylko mnie uderzył.";

    #[test]
    fn first_line_emits_once() {
        let mut t = tracker();
        assert_eq!(runs(&t.observe(&frame(&[A]))), [[A]]);
    }

    #[test]
    fn same_line_next_frame_does_not_re_emit() {
        let mut t = tracker();
        t.observe(&frame(&[A]));
        assert!(t.observe(&frame(&[A])).is_empty());
        assert!(t.observe(&frame(&[A])).is_empty());
    }

    #[test]
    fn second_line_appearing_later_emits_alone() {
        // The core bug: A is already playing, B appears under it. Only B is new.
        let mut t = tracker();
        t.observe(&frame(&[A]));
        assert_eq!(runs(&t.observe(&frame(&[A, B]))), [[B]]);
    }

    #[test]
    fn two_lines_in_one_frame_emit_as_one_run() {
        // Contiguous and both new ⇒ one run; the pack decides whether it is one
        // utterance or two.
        let mut t = tracker();
        assert_eq!(runs(&t.observe(&frame(&[A, B]))), [vec![A, B]]);
    }

    #[test]
    fn changing_the_lower_line_emits_only_the_new_one() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert_eq!(runs(&t.observe(&frame(&[A, C]))), [[C]]);
    }

    #[test]
    fn consecutive_changes_emit_each_once() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert_eq!(runs(&t.observe(&frame(&[A, C]))), [[C]]);
        assert_eq!(runs(&t.observe(&frame(&[A, D]))), [[D]]);
        // ...and back to A alone: nothing left to say.
        assert!(t.observe(&frame(&[A])).is_empty());
    }

    #[test]
    fn removing_a_line_emits_nothing() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert!(t.observe(&frame(&[A])).is_empty());
    }

    #[test]
    fn swapping_vertical_order_does_not_re_emit() {
        // Lines shift as the set changes; identity is the text, not the row.
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert!(t.observe(&frame(&[B, A])).is_empty());
    }

    #[test]
    fn similar_lines_moving_up_keep_their_exact_identity() {
        let a = "Wszystko w porządku?";
        let b = "Wszystko w porzadku?";
        for forget in [1, 5, 60] {
            let mut t = RoiLineTracker::new(cfg(0, forget), THRESHOLD);
            t.observe(&frame(&[a, b]));
            assert_eq!(runs(&t.observe(&frame(&[b, C]))), [[C]]);
            assert!(t.observe(&frame(&[b, C])).is_empty());
        }
    }

    #[test]
    fn new_similar_line_cannot_steal_a_later_exact_match() {
        let a = "Wszystko w porządku?";
        let b = "Wszystko w porzadku?";
        let mut t = tracker();
        t.observe(&frame(&[a]));
        assert_eq!(runs(&t.observe(&frame(&[b, a]))), [[b]]);
        assert!(t.observe(&frame(&[a, b])).is_empty());
    }

    #[test]
    fn lifetime_survives_movement_noise_and_grace_but_not_forgetting() {
        let mut t = RoiLineTracker::new(cfg(0, 2), THRESHOLD);
        let first = t.observe(&frame(&[A, B]));
        let lifetime = first[0].line_lifetimes[1].clone();
        t.observe(&frame(&[B, C]));
        let noisy = t.observe(&frame(&["Wszystko w porzadku?", C]));
        assert!(Arc::ptr_eq(&lifetime, &noisy[0].line_lifetimes[0]));
        t.observe(&[]);
        t.observe(&[]);
        assert!(t.observe(&frame(&["Wszystko w porzadku?"])).is_empty());
        for _ in 0..3 {
            t.observe(&[]);
        }
        let returned = t.observe(&frame(&[B]));
        assert!(!Arc::ptr_eq(&lifetime, &returned[0].line_lifetimes[0]));
    }

    #[test]
    fn line_missing_within_forget_frames_does_not_re_emit() {
        let mut t = RoiLineTracker::new(cfg(0, 3), THRESHOLD);
        t.observe(&frame(&[A]));
        for _ in 0..3 {
            assert!(t.observe(&frame(&[])).is_empty());
        }
        assert!(
            t.observe(&frame(&[A])).is_empty(),
            "OCR flicker must not replay the line"
        );
    }

    #[test]
    fn similar_line_returning_during_grace_is_republished_for_pack_resolution() {
        // The quote-back must reach the pack even when the short absence and
        // similar text preserve the tracked lifetime. A different resolved
        // pack entry still plays; only the same entry is a replay.
        const PLAIN: &str = "Przymknij się, co?";
        const QUOTED: &str = "„Przymknij się, co?”.";

        let mut t = RoiLineTracker::new(cfg(0, 3), THRESHOLD);
        assert_eq!(runs(&t.observe(&frame(&[PLAIN]))), [[PLAIN]]);
        assert!(t.observe(&frame(&[])).is_empty());
        assert_eq!(runs(&t.observe(&frame(&[QUOTED]))), [[QUOTED]]);
    }

    #[test]
    fn a_changed_reading_re_emits_even_without_a_blank_frame() {
        // The logged failure, verbatim: RDR2 swaps the subtitle in place, so
        // the region never goes blank and the second line reads as a growth of
        // the first. The tracker cannot tell that from a completing partial
        // read, so it re-emits and lets the pack decide.
        let mut t = tracker();
        assert_eq!(
            runs(&t.observe(&frame(&["Przymknij się, co?"]))),
            [["Przymknij się, co?"]]
        );
        assert_eq!(
            runs(&t.observe(&frame(&["Przymknij się, co?\"."]))),
            [["Przymknij się, co?\"."]]
        );
    }

    #[test]
    fn a_re_emission_is_marked_as_not_a_first_reading() {
        // What the session needs in order to suppress the flicker without a
        // timer: the run says the region was already showing this line.
        let mut t = tracker();
        let first = t.observe(&frame(&["to urwę ci łeb... Zrozumiano?"]));
        assert!(first[0].first_reading);
        let again = t.observe(&frame(&["to urwę ci leb... Zrozumiano?"]));
        assert!(
            !again[0].first_reading,
            "the region never stopped showing it"
        );
    }

    #[test]
    fn a_line_returning_after_being_forgotten_is_a_first_reading_again() {
        // Once the slot is dropped the history goes with it, so a line the game
        // genuinely says again plays again.
        let mut t = RoiLineTracker::new(cfg(0, 3), THRESHOLD);
        t.observe(&frame(&[A]));
        for _ in 0..4 {
            t.observe(&frame(&[]));
        }
        let back = t.observe(&frame(&[A]));
        assert!(back[0].first_reading);
    }

    #[test]
    fn an_unchanged_reading_never_re_emits() {
        let mut t = tracker();
        t.observe(&frame(&[A]));
        for _ in 0..5 {
            assert!(t.observe(&frame(&[A])).is_empty());
        }
    }

    #[test]
    fn a_noisy_re_read_stays_one_tracked_line() {
        // A near-miss re-read still *claims* the same slot, so the region does
        // not accumulate a tracked line per misread frame. It re-emits — the
        // pack, not this threshold, decides whether it is the same utterance —
        // but identity, ordering and the forget window are unaffected.
        let mut t = RoiLineTracker::new(cfg(0, 3), THRESHOLD);
        t.observe(&frame(&["Przymknij się, co?"]));
        t.observe(&frame(&["Przymknij sie, co?"]));
        assert_eq!(t.tracked_len(), 1);
    }

    #[test]
    fn line_missing_beyond_forget_frames_re_emits_on_return() {
        // The grace window: once genuinely gone, the same text is a new line.
        let mut t = RoiLineTracker::new(cfg(0, 3), THRESHOLD);
        t.observe(&frame(&[A]));
        for _ in 0..4 {
            t.observe(&frame(&[]));
        }
        assert_eq!(runs(&t.observe(&frame(&[A]))), [[A]]);
    }

    #[test]
    fn empty_frame_ages_every_tracked_line() {
        let mut t = RoiLineTracker::new(cfg(0, 2), THRESHOLD);
        t.observe(&frame(&[A, B]));
        assert_eq!(t.tracked_len(), 2);
        for _ in 0..3 {
            t.observe(&frame(&[]));
        }
        assert_eq!(t.tracked_len(), 0);
    }

    #[test]
    fn ocr_noise_within_the_threshold_is_the_same_tracked_line() {
        let mut t = tracker();
        t.observe(&frame(&["Wszystko w porządku?"]));
        t.observe(&frame(&["Wszystko w porzadku?"]));
        assert_eq!(t.tracked_len(), 1);
    }

    #[test]
    fn partial_read_completing_updates_in_place() {
        // A truncated first read that later completes is one tracked line, not
        // two, and the completed text is what the tracker carries forward. The
        // completing read does re-emit — it is indistinguishable here from the
        // next subtitle growing out of the previous one — and the pack settles
        // it: both readings resolve to the same entry, so only one clip plays.
        let mut t = tracker();
        t.observe(&frame(&["Nie wiem, co się stało"]));
        assert_eq!(
            runs(&t.observe(&frame(&["Nie wiem, co się stało tamtej nocy."]))),
            [["Nie wiem, co się stało tamtej nocy."]]
        );
        // Settled now: an unchanged reading goes quiet again.
        assert!(t
            .observe(&frame(&["Nie wiem, co się stało tamtej nocy."]))
            .is_empty());
        assert_eq!(t.tracked_len(), 1);
    }

    #[test]
    fn coalesce_frames_delays_a_new_line_by_one_frame() {
        let mut t = RoiLineTracker::new(cfg(1, 5), THRESHOLD);
        assert!(
            t.observe(&frame(&[A])).is_empty(),
            "first sighting waits for confirmation"
        );
        assert_eq!(runs(&t.observe(&frame(&[A]))), [[A]]);
    }

    #[test]
    fn coalescing_merges_lines_that_appear_a_frame_apart() {
        // The word-wrap case: OCR reveals the first half a tick before the
        // second. With coalescing they emit as one run and reach the pack as
        // one utterance.
        let mut t = RoiLineTracker::new(cfg(1, 5), THRESHOLD);
        assert!(t
            .observe(&frame(&["Nie wiem, co się stało tamtej nocy, ale"]))
            .is_empty());
        assert_eq!(
            runs(&t.observe(&frame(&[
                "Nie wiem, co się stało tamtej nocy, ale",
                "na pewno nie byłem tam sam."
            ]))),
            [vec![
                "Nie wiem, co się stało tamtej nocy, ale",
                "na pewno nie byłem tam sam."
            ]]
        );
    }

    #[test]
    fn new_line_between_two_emitted_lines_is_its_own_run() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert_eq!(runs(&t.observe(&frame(&[A, C, B]))), [[C]]);
    }

    #[test]
    fn two_new_lines_split_by_an_emitted_one_are_two_runs() {
        let mut t = tracker();
        t.observe(&frame(&[B]));
        assert_eq!(runs(&t.observe(&frame(&[A, B, C]))), [vec![A], vec![C]]);
    }

    #[test]
    fn emissions_are_returned_in_reading_order() {
        let mut t = tracker();
        assert_eq!(runs(&t.observe(&frame(&[A, B]))), [vec![A, B]]);
        let mut t = tracker();
        assert_eq!(runs(&t.observe(&frame(&[B, A]))), [vec![B, A]]);
    }

    #[test]
    fn held_len_counts_lines_on_screen_that_already_played() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        assert_eq!(t.held_len(), 2);
        t.observe(&frame(&[A]));
        assert_eq!(t.held_len(), 1);
    }

    #[test]
    fn tracker_state_is_bounded_by_max_tracked_lines() {
        let mut t = RoiLineTracker::new(cfg(0, 60), THRESHOLD);
        for i in 0..(MAX_TRACKED_LINES * 3) {
            t.observe(&frame(&[&format!("unikalna linia numer {i}")]));
        }
        assert!(t.tracked_len() <= MAX_TRACKED_LINES);
    }

    #[test]
    fn clear_forgets_everything() {
        let mut t = tracker();
        t.observe(&frame(&[A, B]));
        t.clear();
        assert_eq!(t.tracked_len(), 0);
        assert_eq!(runs(&t.observe(&frame(&[A]))), [[A]]);
    }

    #[test]
    fn confidence_and_unstripped_reading_are_carried_through() {
        let mut t = tracker();
        let mut l = OcrTextLine::new("hello there", 0.42);
        l.text_unstripped = Some("Arthur: hello there".to_owned());
        let out = t.observe(&[l]);
        assert_eq!(out[0].lines[0].confidence, 0.42);
        assert_eq!(
            out[0].lines[0].text_unstripped.as_deref(),
            Some("Arthur: hello there")
        );
    }
}
