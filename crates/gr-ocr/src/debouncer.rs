//! Stages 7 + 8 — per-ROI FSM debounce plus the emission-ring dedup gate.
//! Extracted so the synchronous [`crate::pipeline::OcrPipeline`] and the async
//! provider's inference task run the *same* debounce logic and can never
//! drift.

use std::collections::HashMap;

use gr_core::MultiLineTracking;

use crate::emission_gate::EmissionGate;
use crate::fsm::{FsmConfig, FsmStatus, FsmTransition, SubtitleFsm};
use crate::line_tracker::{RoiLineTracker, TrackedEmission};
use crate::types::OcrTextLine;

#[derive(Debug)]
pub struct SubtitleDebouncer {
    fsm: HashMap<String, SubtitleFsm>,
    /// Per-ROI multi-line trackers, allocated on first use. Only ROIs that
    /// opted into `RoiPreset::multi_line` ever get one — a joined-mode ROI
    /// keeps using `fsm` and never touches this map.
    trackers: HashMap<String, RoiLineTracker>,
    gate: EmissionGate,
    similarity_threshold: f64,
    stable_frames: u32,
    typewriter: bool,
}

impl SubtitleDebouncer {
    #[must_use]
    pub fn new(emission_similarity: f32, stable_frames: u8, typewriter: bool) -> Self {
        Self {
            fsm: HashMap::new(),
            trackers: HashMap::new(),
            gate: EmissionGate::new(emission_similarity as f64, typewriter),
            similarity_threshold: emission_similarity as f64,
            stable_frames: u32::from(stable_frames),
            typewriter,
        }
    }

    /// Drop all per-ROI FSM + tracker + emission state.
    pub fn clear(&mut self) {
        self.fsm.clear();
        self.trackers.clear();
        self.gate.clear();
    }

    /// Stage 7, multi-line variant — advance this ROI's line tracker with the
    /// frame's kept lines (in reading order) and return the runs ready to
    /// emit. Forward their lifetimes to the session without a text/time ring:
    /// identical text in different lifetimes can be distinct speaker replies.
    ///
    /// Lives here beside [`Self::fsm_transition`] so the live inference task
    /// and the synchronous dev-preview pipeline share one implementation and
    /// cannot drift.
    pub fn track(
        &mut self,
        roi_name: &str,
        lines: &[OcrTextLine],
        config: &MultiLineTracking,
    ) -> Vec<TrackedEmission> {
        self.track_at(roi_name, lines, config, std::time::Instant::now())
    }

    /// [`Self::track`] with the frame's monotonic capture instant, so every
    /// emitted run can anchor the session's end-to-end latency at the frame
    /// that first recognized it. Callers that also measured the tick's OCR
    /// stages use [`Self::track_with_timing`].
    pub fn track_at(
        &mut self,
        roi_name: &str,
        lines: &[OcrTextLine],
        config: &MultiLineTracking,
        captured_at: std::time::Instant,
    ) -> Vec<TrackedEmission> {
        self.track_with_timing(
            roi_name,
            lines,
            config,
            crate::recognition_timing::RecognitionTiming::unmeasured(captured_at),
        )
    }

    /// [`Self::track_at`] with the full recognition-tick packet, so a tracked
    /// run's capture anchor, stage costs and `debounce_ms` start all describe
    /// one occurrence. The live inference task uses this form.
    pub fn track_with_timing(
        &mut self,
        roi_name: &str,
        lines: &[OcrTextLine],
        config: &MultiLineTracking,
        timing: crate::recognition_timing::RecognitionTiming,
    ) -> Vec<TrackedEmission> {
        let threshold = self.similarity_threshold;
        if !self.trackers.contains_key(roi_name) {
            self.trackers.insert(
                roi_name.to_owned(),
                RoiLineTracker::new(config.clone(), threshold),
            );
        }
        self.trackers
            .get_mut(roi_name)
            .expect("just inserted")
            .observe_with_timing(lines, timing)
    }

    /// Lines on screen across every tracked ROI that have already been emitted
    /// — the repeats the tracker is suppressing. Diagnostics only.
    #[must_use]
    pub fn tracked_held(&self) -> usize {
        self.trackers.values().map(RoiLineTracker::held_len).sum()
    }

    /// `true` when the tracked ROI `roi_name` holds a short line waiting for
    /// its confirming reading. See [`RoiLineTracker::awaiting_confirmation`].
    #[must_use]
    pub fn awaiting_confirmation(&self, roi_name: &str) -> bool {
        self.trackers
            .get(roi_name)
            .is_some_and(RoiLineTracker::awaiting_confirmation)
    }

    fn ensure_fsm(&mut self, roi_name: &str) {
        if !self.fsm.contains_key(roi_name) {
            self.fsm.insert(
                roi_name.to_owned(),
                SubtitleFsm::new(FsmConfig {
                    similarity_threshold: self.similarity_threshold,
                    stable_frames: self.stable_frames,
                    disappear_frames: 5,
                    typewriter: self.typewriter,
                }),
            );
        }
    }

    /// Stage 7 — advance the per-ROI FSM with the joined subtitle text.
    pub fn fsm_transition(&mut self, roi_name: &str, joined: &str, avg_conf: f32) -> FsmTransition {
        self.ensure_fsm(roi_name);
        self.fsm
            .get_mut(roi_name)
            .expect("fsm allocated above")
            .update(joined, avg_conf)
    }

    /// Whether the `Emit` [`Self::fsm_transition`] just returned for `roi_name`
    /// was the first reading of a newly-appeared subtitle. Only meaningful
    /// immediately after that call returned `Emit`; `true` for an ROI with no
    /// FSM yet, matching the "assume new" default everywhere else.
    #[must_use]
    pub fn fsm_first_reading(&self, roi_name: &str) -> bool {
        self.fsm
            .get(roi_name)
            .is_none_or(SubtitleFsm::last_emit_was_first_reading)
    }

    /// Where `roi_name`'s FSM stands after its latest update; `Idle` for an
    /// ROI that has none yet. Diagnostics only.
    #[must_use]
    pub fn fsm_status(&self, roi_name: &str) -> FsmStatus {
        self.fsm
            .get(roi_name)
            .map_or(FsmStatus::Idle, SubtitleFsm::status)
    }

    /// Stage 8 — consult the emission ring; `true` means "emit this line".
    pub fn gate_emit(&mut self, roi_name: &str, joined: &str) -> bool {
        // A new on-screen occurrence may repeat the previous text immediately
        // (two speakers saying "hello"). The ring only deduplicates re-readings.
        if self.fsm_first_reading(roi_name) {
            self.gate.clear_roi(roi_name);
        }
        self.gate.maybe_emit(roi_name, joined)
    }

    /// Run Stages 7 + 8 together and return the line to emit, if any. Used by
    /// the async inference task, which does not need per-stage timings.
    pub fn decide(&mut self, roi_name: &str, joined: &str, avg_conf: f32) -> Option<OcrTextLine> {
        let transition: FsmTransition = self.fsm_transition(roi_name, joined, avg_conf);
        if transition.emits() && self.gate_emit(roi_name, joined) {
            Some(OcrTextLine::new(joined.to_owned(), avg_conf))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_greetings_after_disappearance_both_emit_without_a_timer() {
        let mut d = debouncer();
        assert!(d.decide("dialog", "cześć!", 0.9).is_some());
        for _ in 0..5 {
            d.decide("dialog", "", 0.0);
        }
        assert!(d.decide("dialog", "cześć!", 0.9).is_some());
    }

    fn debouncer() -> SubtitleDebouncer {
        SubtitleDebouncer::new(0.85, 0, false)
    }

    /// Coalescing off, so one frame in is one decision out — these tests are
    /// about per-ROI isolation, not the coalesce window.
    fn cfg() -> MultiLineTracking {
        MultiLineTracking {
            coalesce_frames: 0,
            ..MultiLineTracking::default()
        }
    }

    fn lines(texts: &[&str]) -> Vec<OcrTextLine> {
        texts.iter().map(|t| OcrTextLine::new(*t, 0.9)).collect()
    }

    fn texts(emissions: &[TrackedEmission]) -> Vec<Vec<&str>> {
        emissions
            .iter()
            .map(|e| e.lines.iter().map(|l| l.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn trackers_are_isolated_per_roi() {
        // Two regions showing the same text must each play it — the dedup is
        // per ROI, exactly as it is for the FSM and the emission ring.
        let mut d = debouncer();
        let cfg = cfg();
        assert_eq!(
            texts(&d.track("top", &lines(&["ta sama kwestia"]), &cfg)),
            [["ta sama kwestia"]]
        );
        assert_eq!(
            texts(&d.track("bottom", &lines(&["ta sama kwestia"]), &cfg)),
            [["ta sama kwestia"]]
        );
    }

    #[test]
    fn a_tracker_is_only_allocated_for_rois_that_opt_in() {
        let mut d = debouncer();
        d.fsm_transition("joined", "zwykła kwestia", 0.9);
        assert_eq!(d.tracked_held(), 0);
        assert!(d.trackers.is_empty());
    }

    #[test]
    fn tracked_held_counts_suppressed_repeats_across_rois() {
        let mut d = debouncer();
        let cfg = cfg();
        d.track("top", &lines(&["pierwsza", "druga"]), &cfg);
        d.track("bottom", &lines(&["trzecia"]), &cfg);
        assert_eq!(d.tracked_held(), 3);
    }

    #[test]
    fn clear_drops_tracker_state_too() {
        let mut d = debouncer();
        let cfg = cfg();
        d.track("top", &lines(&["kwestia"]), &cfg);
        d.clear();
        assert_eq!(d.tracked_held(), 0);
        assert_eq!(
            texts(&d.track("top", &lines(&["kwestia"]), &cfg)),
            [["kwestia"]]
        );
    }
}
