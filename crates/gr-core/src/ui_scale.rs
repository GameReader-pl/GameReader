use serde::{Deserialize, Serialize};
use specta::Type;

/// How a game's interface follows the capture resolution, for an
/// [`crate::RoiGeometry::Anchored`] ROI.
///
/// Every share-based threshold of a [`crate::RoiPreset`] is measured against
/// the ROI crop. Projecting the ROI the way the game draws its subtitles keeps
/// those thresholds right at any resolution without touching them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UiScale {
    /// The interface grows with the screen: the ROI scales uniformly by the
    /// smaller of the width and height ratios. Every preset written before
    /// this setting existed behaves this way.
    #[default]
    WithResolution,
    /// The interface keeps its pixel size at every resolution (common in
    /// older games): the ROI keeps the reference crop's exact pixel size,
    /// pinned to its anchor.
    Fixed,
}
