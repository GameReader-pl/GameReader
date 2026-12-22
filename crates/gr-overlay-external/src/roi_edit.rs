use gr_core::RoiRect;

/// One ROI edit committed by dragging its corners/body in the overlay's
/// interactive edit mode. `rect` is already normalized to `[0, 1]` against
/// the capture target's pixel dimensions the drag happened at, and is always
/// meant to be paired with `RoiGeometry::Stretch` — dragging live at the
/// player's actual resolution already produces the correct box for that
/// resolution, so there is nothing to re-anchor.
#[derive(Debug, Clone, PartialEq)]
pub struct RoiEditCommitted {
    /// Which ROI was edited (matches `RoiPreset::name`).
    pub roi_name: String,
    /// The dragged rectangle, normalized `[0, 1]`.
    pub rect: RoiRect,
}
