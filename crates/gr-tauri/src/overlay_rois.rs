use gr_core::{ActiveRoi, OverlayRoiSource};

#[derive(Debug, Default)]
pub struct EmptyOverlayRois;

impl OverlayRoiSource for EmptyOverlayRois {
    fn active_rois(&self) -> Vec<ActiveRoi> {
        Vec::new()
    }
}
