//! Per-ROI gate state, consolidated so the async provider and the sync
//! pipeline share one struct instead of parallel maps.

use crate::frame_diff::{CropSignature, InkAnchor};

/// Per-ROI gate state: the two change-detection anchors, plus the hold gate's
/// skip streak.
///
/// Both anchors are taken on ticks that **actually ran detection**, and a
/// hold-skip deliberately leaves them alone. Refreshing an anchor from a skipped
/// tick would let the reference drift a tolerance at a time until it no longer
/// described the text the pipeline believes is on screen.
#[derive(Debug, Default)]
pub struct RoiGateState {
    /// Detection-output fingerprint of the last recognized frame — quantized
    /// boxes plus each crop's ink. Gates *recognition*.
    pub crop_sig: Option<CropSignature>,
    /// Whole-ROI ink fingerprint of the frame the last real detection ran on.
    /// Gates *detection*.
    ///
    /// Whole-ROI rather than per-box on purpose: a per-box check cannot see a
    /// second speaker's line, or a new wrapped line, appearing somewhere the
    /// last frame had no text.
    pub hold: Option<InkAnchor>,
    /// Consecutive ticks the hold gate has skipped detection for. Bounded by
    /// the caller's budget so a real detection always runs eventually.
    pub held_skips: u16,
    /// HDR captures only: paper white the subtitle colours were last found
    /// at. Diagnostic, so a change is logged once instead of every frame.
    pub paper_white_nits: Option<u16>,
}

impl RoiGateState {
    /// No subtitle here (signal mask failed, or detection found no text): drop
    /// both anchors and the skip streak, so a reappearing identical subtitle is
    /// always detected afresh.
    pub fn clear_anchors(&mut self) {
        self.crop_sig = None;
        self.hold = None;
        self.held_skips = 0;
    }
}
