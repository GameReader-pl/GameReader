//! Shared gate logic. Both the async provider and the synchronous dev-preview
//! pipeline (`pipeline.rs`) call [`pre_detect_gate`] / [`hold_gate`] /
//! [`post_detect_gate`], so the two paths run identical gating and can never
//! drift.
//!
//! Three gates, in the order a frame meets them:
//!
//! 1. **Pre-detect: signal presence.** Signal ROIs only; colour count below the
//!    floor ⇒ `NoText`. Grayscale conversion belongs to preprocessing.
//! 2. **Hold gate (on the raw crop, before preprocessing).** Whole-ROI
//!    subtitle-colour fingerprint unchanged from the frame the last real
//!    detection ran on ⇒ skip preprocessing, detection *and* recognition, and
//!    replay the cached reading. Requires the ROI to configure
//!    `signal_detection`; see [`hold_gate`].
//! 3. **Post-detect: crop signature.** The detector's boxes and their ink are
//!    unchanged ⇒ skip recognition.
//!
//! # None of these may cost a subtitle
//!
//! Sampling cadence is not part of any gate: the capture ticker runs at
//! `capture_interval` regardless, so every frame examined without these gates is
//! still examined with them. A gate only changes *how* "did anything change?" is
//! answered — a pixel scan instead of a model pass — so there is no window in
//! which a subtitle can appear and vanish unobserved.
//!
//! That leaves one failure mode, "the cheap check missed a real change", and
//! every gate here is built to fail toward running the model: no anchor yet, a
//! dimension mismatch, an unmeasurable region, or a spent skip budget all answer
//! "changed". A first appearance is unreachable by construction — the anchors
//! only exist once a real detection has already run.

use std::sync::atomic::Ordering;

use gr_core::SubtitleDetectionConfig;
use image::DynamicImage;
use tracing::debug;

use crate::engine::DetectedCrop;
use crate::frame_diff::{
    crop_signature, crop_signatures_match, signal_anchor_of, HoldMatch, InkAnchor, SignalProfile,
};

pub use crate::cadence::CaptureCadence;
pub use crate::gate_state::RoiGateState;
pub use crate::gate_stats::GateStats;

/// What [`pre_detect_gate`] decided about a frame.
#[derive(Debug)]
pub enum PreDetectDecision {
    /// No subtitle can be present (signal-mask fail). The crop-signature
    /// anchor has been cleared.
    NoText,
    /// Frame passed the signal mask (or has no signal config): run preprocess
    /// + detection.
    Proceed,
}

/// Run the pre-detection gate for one ROI frame. When `signal_cfg` is `Some`
/// and the matched-pixel count is below `min_signal_pixels`, the frame is
/// dropped as `NoText` (and the crop-signature anchor is cleared so a
/// reappearing identical subtitle always re-detects). Otherwise the frame
/// proceeds to preprocessing + detection.
pub fn pre_detect_gate(
    roi_name: &str,
    state: &mut RoiGateState,
    crop: &DynamicImage,
    signal_cfg: Option<&SubtitleDetectionConfig>,
    stats: &GateStats,
) -> PreDetectDecision {
    if let Some(cfg) = signal_cfg {
        // `passes_fast`, not `count`: the gate only needs the verdict, and on a
        // frame that carries a subtitle it settles long before the end of the
        // ROI. The exact counts are for the rejection diagnostic only, so they
        // are recomputed lazily — a rejected frame was scanned in full anyway,
        // but only pay for the second pass when someone is listening.
        if !crate::signal_mask::passes_fast(crop, cfg) {
            if tracing::enabled!(tracing::Level::DEBUG) {
                let evaluation = crate::signal_mask::evaluate(crop, cfg);
                debug!(
                    roi = %roi_name,
                    union = evaluation.union,
                    per_signal = ?evaluation.per_signal,
                    excluded = evaluation.excluded,
                    total = evaluation.total,
                    floor = evaluation.floor,
                    ceilings = ?evaluation.ceilings,
                    verdict = ?evaluation.verdict,
                    "pre-detect gate: signal-mask rejected the frame (treated as no subtitle)"
                );
            }
            stats.signal_mask_fail.fetch_add(1, Ordering::Relaxed);
            state.clear_anchors();
            return PreDetectDecision::NoText;
        }
    }

    PreDetectDecision::Proceed
}

/// Build the whole-ROI hold anchor for a raw crop, or `None` when this ROI
/// cannot support a hold. Callers take this **before** preprocessing consumes the
/// crop and hand it to `post_detect_gate` on a tick that really ran detection.
///
/// `None` when the ROI configures no `signal_detection`, which is not an
/// oversight: without a subtitle colour there is no scene-independent way to ask
/// "did anything text-like change anywhere in this ROI?", and a luma-based answer
/// tracks the game scene instead (see the `frame_diff` module docs). Such an ROI
/// simply keeps running detection every tick — correct, just not cheap.
#[must_use]
pub fn hold_anchor(
    crop: &DynamicImage,
    signal_cfg: Option<&SubtitleDetectionConfig>,
) -> Option<InkAnchor> {
    signal_anchor_of(crop, signal_cfg?)
}

/// Hold gate: run on the **raw crop**, before preprocessing. Returns `true` when
/// the whole ROI still carries the same subtitle-coloured pixels, in the same
/// places, as the frame the last real detection ran on — the caller then skips
/// preprocessing, detection *and* recognition, and replays the cached reading.
///
/// Raw rather than prepared because the signals are RGB: grayscale preprocessing
/// destroys exactly the information this gate keys on. Skipping preprocessing too
/// is the happy side effect.
///
/// `max_skips` is the consecutive-skip budget; `0` disables the gate entirely
/// (what the dev preview passes, and what `hold_skip_detection = false` turns
/// off). Once the budget is spent a real detection is forced, so anything the
/// fingerprint fails to notice still surfaces within `max_skips` ticks.
///
/// A skip deliberately does **not** refresh `state.hold`: the anchor stays the
/// frame detection last actually ran on, so drift cannot accumulate one tolerance
/// at a time across a long hold.
pub fn hold_gate(
    state: &mut RoiGateState,
    current: Option<&SignalProfile<'_>>,
    max_skips: u16,
    stats: &GateStats,
) -> bool {
    if max_skips == 0 {
        return false;
    }
    // No anchor ⇒ no prior detection (or no signal config) ⇒ this could be a
    // first appearance, which is never gated.
    let Some(anchor) = state.hold.as_ref() else {
        return false;
    };
    if state.held_skips >= max_skips {
        // Budget spent: force a real detection on this tick.
        state.held_skips = 0;
        stats.hold_redetects.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    let Some(comparison) = current.and_then(|sample| sample.compare(anchor)) else {
        return false;
    };
    match comparison {
        HoldMatch::Same => {}
        // Every miss is counted by reason, and the tolerance case carries its
        // distances, because "the gate never fires" is otherwise unactionable —
        // an ROI that resizes every tick and one whose text genuinely moves look
        // identical from the outside.
        miss => {
            match miss {
                HoldMatch::Resized { was, now } => {
                    stats.hold_miss_resized.fetch_add(1, Ordering::Relaxed);
                    debug!(?was, ?now, "hold gate: ROI changed size between ticks");
                }
                HoldMatch::Sparse {
                    anchor_ink,
                    now_ink,
                } => {
                    stats.hold_miss_sparse.fetch_add(1, Ordering::Relaxed);
                    debug!(anchor_ink, now_ink, "hold gate: too little ink to compare");
                }
                HoldMatch::Moved(d) => {
                    stats.hold_miss_moved.fetch_add(1, Ordering::Relaxed);
                    debug!(
                        anchor_ink = d.anchor_ink,
                        now_ink = d.now_ink,
                        d_total = d.d_total,
                        total_budget = d.total_budget,
                        d_columns = d.d_columns,
                        d_rows = d.d_rows,
                        dist_budget = d.dist_budget,
                        "hold gate: ink moved beyond tolerance"
                    );
                }
                HoldMatch::Same => unreachable!(),
            }
            state.held_skips = 0;
            return false;
        }
    }
    state.held_skips += 1;
    stats.hold_skipped.fetch_add(1, Ordering::Relaxed);
    true
}

/// Crop-signature gate, run after detection. Returns `true` when the detected
/// boxes + their ink match the previous frame (same text over a moving
/// background) — the caller then skips recognition and replays the cache. Its
/// only failure mode is running recognition one extra time, never a missed
/// line, since detection already ran and localized the text.
///
/// Also installs `hold`, the [`hold_gate`] anchor the caller built from this
/// tick's raw crop (via [`hold_anchor`]), because this runs on exactly the ticks
/// that ran detection — the only state a hold may ever be anchored to. Pass
/// `None` to leave the ROI unable to hold.
pub fn post_detect_gate(
    state: &mut RoiGateState,
    hold: Option<InkAnchor>,
    crops: &[DetectedCrop],
    stats: &GateStats,
) -> bool {
    let sig = crop_signature(crops);
    let unchanged = state
        .crop_sig
        .as_ref()
        .is_some_and(|prev| crop_signatures_match(prev, &sig));
    state.crop_sig = Some(sig);
    state.hold = hold;
    state.held_skips = 0;
    if unchanged {
        stats.crop_sig_unchanged.fetch_add(1, Ordering::Relaxed);
    }
    unchanged
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{SignalCombinator, SubtitleDetectionConfig, SubtitleSignal};
    use image::{Rgba, RgbaImage};

    fn solid(rgb: (u8, u8, u8)) -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            64,
            64,
            Rgba([rgb.0, rgb.1, rgb.2, 255]),
        ))
    }

    fn white_signal_cfg() -> SubtitleDetectionConfig {
        SubtitleDetectionConfig {
            signals: vec![SubtitleSignal::new([255, 255, 255], 5)],
            combinator: SignalCombinator::Any,
            min_signal_pixels: 10,
            ..SubtitleDetectionConfig::default()
        }
    }

    #[test]
    fn no_signal_cfg_always_proceeds() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let d = pre_detect_gate("r", &mut state, &solid((0, 0, 0)), None, &stats);
        assert!(matches!(d, PreDetectDecision::Proceed));
        assert_eq!(
            stats
                .signal_mask_fail
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn signal_mask_fail_returns_notext_and_clears_crop_sig() {
        let mut state = RoiGateState {
            crop_sig: Some(vec![]),
            ..RoiGateState::default()
        };
        let stats = GateStats::default();
        let cfg = white_signal_cfg();
        let d = pre_detect_gate("r", &mut state, &solid((0, 0, 0)), Some(&cfg), &stats);
        assert!(matches!(d, PreDetectDecision::NoText));
        assert!(state.crop_sig.is_none());
        assert_eq!(
            stats
                .signal_mask_fail
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
    }

    #[test]
    fn signal_mask_pass_proceeds() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let cfg = SubtitleDetectionConfig {
            min_signal_pixels: 1,
            ..white_signal_cfg()
        };
        let d = pre_detect_gate("r", &mut state, &solid((255, 255, 255)), Some(&cfg), &stats);
        assert!(matches!(d, PreDetectDecision::Proceed));
        assert_eq!(
            stats
                .signal_mask_fail
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    fn check_hold(
        state: &mut RoiGateState,
        frame: &DynamicImage,
        budget: u16,
        stats: &GateStats,
    ) -> bool {
        let cfg = white_signal_cfg();
        let sample = SignalProfile::new(frame, &cfg);
        hold_gate(state, sample.as_ref(), budget, stats)
    }

    /// A raw colour frame with white "text" on a dark scene, so a signal anchor
    /// can be taken. `shift` moves the strokes, making it a different frame.
    fn text_frame(shift: u32) -> DynamicImage {
        let mut img = RgbaImage::from_pixel(320, 64, Rgba([20, 30, 40, 255]));
        for i in 0..10 {
            let x0 = 8 + i * 30 + shift;
            for dx in 0..6 {
                for y in 16..48 {
                    if x0 + dx < 320 {
                        img.put_pixel(x0 + dx, y, Rgba([255, 255, 255, 255]));
                    }
                }
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    /// The anchor a detecting tick would install for `frame`.
    fn anchor_for(frame: &DynamicImage) -> Option<crate::frame_diff::InkAnchor> {
        hold_anchor(frame, Some(&white_signal_cfg()))
    }

    fn crops_for(bbox: [f64; 4]) -> Vec<DetectedCrop> {
        vec![DetectedCrop {
            image: text_frame(0),
            bbox,
        }]
    }

    /// A hold must never gate a frame the pipeline has not detected on yet —
    /// otherwise a subtitle's first appearance could be skipped.
    #[test]
    fn without_an_anchor_the_hold_gate_never_fires() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        assert!(!check_hold(&mut state, &text_frame(0), 3, &stats));
        assert_eq!(state.held_skips, 0);
    }

    /// An ROI with no subtitle colour cannot be fingerprinted scene-independently
    /// (see the `frame_diff` module docs), so it never holds and keeps paying for
    /// detection. Correct, just not cheap — and it must fail this way, not by
    /// guessing from luma.
    #[test]
    fn an_roi_without_a_signal_config_can_never_hold() {
        let frame = text_frame(0);
        assert!(hold_anchor(&frame, None).is_none());

        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        post_detect_gate(
            &mut state,
            None,
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        assert!(state.hold.is_none());
        assert!(!check_hold(&mut state, &frame, 3, &stats));
    }

    #[test]
    fn a_zero_budget_disables_the_hold_gate() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let frame = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&frame),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        assert!(state.hold.is_some(), "detection anchors the hold");
        // What the dev preview passes: always detect.
        assert!(!check_hold(&mut state, &frame, 0, &stats));
    }

    #[test]
    fn an_unchanged_frame_holds_until_the_budget_is_spent() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let frame = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&frame),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );

        // Three skips, then the budget forces a real detection.
        for tick in 1..=3 {
            assert!(
                check_hold(&mut state, &frame, 3, &stats),
                "tick {tick} should hold"
            );
        }
        assert!(
            !check_hold(&mut state, &frame, 3, &stats),
            "the 4th tick must force a real detection"
        );
        assert_eq!(state.held_skips, 0, "the streak resets on the forced pass");
        assert_eq!(stats.hold_skipped.load(Ordering::Relaxed), 3);
        assert_eq!(stats.hold_redetects.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_changed_frame_breaks_the_hold_and_resets_the_streak() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let frame = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&frame),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        assert!(check_hold(&mut state, &frame, 8, &stats));
        assert_eq!(state.held_skips, 1);

        // The subtitle changed: the gate must fall through to detection.
        assert!(!check_hold(&mut state, &text_frame(12), 8, &stats));
        assert_eq!(state.held_skips, 0);
    }

    /// The anchor must stay the frame detection actually ran on. Refreshing it
    /// from skipped ticks would let it drift a tolerance at a time until it no
    /// longer described the text the pipeline believes is on screen.
    #[test]
    fn a_hold_skip_does_not_refresh_the_anchor() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let frame = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&frame),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        let anchored = state.hold.clone();
        assert!(check_hold(&mut state, &frame, 8, &stats));
        assert_eq!(state.hold, anchored);
    }

    #[test]
    fn detection_reanchors_the_hold_and_clears_the_streak() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let first = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&first),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        assert!(check_hold(&mut state, &first, 8, &stats));
        assert_eq!(state.held_skips, 1);

        let moved = text_frame(12);
        post_detect_gate(
            &mut state,
            anchor_for(&moved),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        assert_eq!(state.held_skips, 0);
        // The anchor now describes the new frame, not the old one.
        assert!(check_hold(&mut state, &moved, 8, &stats));
    }

    /// A miss must say *why*. "The gate never fires" is otherwise unactionable:
    /// an ROI whose capture geometry moves and one whose text really changed look
    /// identical from the outside, and they need opposite fixes.
    #[test]
    fn a_miss_is_attributed_to_a_reason() {
        use crate::frame_diff::HoldMatch;
        let frame = text_frame(0);
        let a = anchor_for(&frame).expect("anchor");
        assert!(matches!(a.compare(&frame), HoldMatch::Same));

        // Text moved: comparable, but outside tolerance.
        match a.compare(&text_frame(12)) {
            HoldMatch::Moved(d) => {
                assert!(d.d_columns > d.dist_budget || d.d_total > d.total_budget);
                assert!(d.anchor_ink > 0 && d.now_ink > 0);
            }
            other => panic!("expected Moved, got {other:?}"),
        }

        // A differently sized ROI is not comparable at all.
        let mut wide = RgbaImage::from_pixel(400, 64, Rgba([20, 30, 40, 255]));
        for x in 0..200 {
            for y in 16..48 {
                wide.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        assert!(matches!(
            a.compare(&DynamicImage::ImageRgba8(wide)),
            HoldMatch::Resized { .. }
        ));

        // Nothing subtitle-coloured left: sparse, not "same".
        let blank =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(320, 64, Rgba([20, 30, 40, 255])));
        assert!(matches!(a.compare(&blank), HoldMatch::Sparse { .. }));
    }

    #[test]
    fn clearing_anchors_drops_the_hold_too() {
        let mut state = RoiGateState::default();
        let stats = GateStats::default();
        let frame = text_frame(0);
        post_detect_gate(
            &mut state,
            anchor_for(&frame),
            &crops_for([0.0, 0.0, 320.0, 64.0]),
            &stats,
        );
        state.clear_anchors();
        assert!(state.hold.is_none());
        assert!(state.crop_sig.is_none());
        assert!(!check_hold(&mut state, &frame, 3, &stats));
    }
}
