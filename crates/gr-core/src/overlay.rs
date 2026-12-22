use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{CaptureTarget, CenterLineBand, PixelRect, RoiSpec};

/// One ROI rectangle to render on the overlay. Name is matched against the
/// pack's [`crate::RoiPreset::name`] so the renderer can label the box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct OverlayRoi {
    /// Human-readable ROI label (matches `RoiPreset::name`).
    pub name: String,
    /// ROI rectangle in capture-target pixel coordinates.
    pub rect: PixelRect,
    /// Enabled center-line bands to draw as guides inside `rect`, empty when
    /// the ROI has no active filter or the `show_center_lines` setting is off.
    ///
    /// The band ratios are fractions of the **preprocessed OCR image** width,
    /// not of `rect`. Every uniform-scale preprocessing step (grayscale,
    /// threshold, morphology, resize, canny) preserves width fractions, so
    /// projecting them onto `rect` is exact. A pipeline containing
    /// `PreprocessingStep::Rotate` would break that correspondence — the guides
    /// would be drawn where the filter *isn't*. Modelling rotation here is not
    /// worth it; the guides are an authoring aid, not a contract.
    pub bands: Vec<CenterLineBand>,
}

/// What the overlay window renders for the current session: branding text,
/// ROI rectangles, and the target frame dimensions (so the overlay window
/// scales correctly regardless of the host monitor).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct OverlayScene {
    /// Branding label rendered on the overlay (e.g. session status pill).
    pub branding: Option<String>,
    /// ROI rectangles to draw.
    pub rois: Vec<OverlayRoi>,
    /// Capture-target width in pixels.
    pub target_width: u32,
    /// Capture-target height in pixels.
    pub target_height: u32,
    /// Transient OSD volume (`0..=SoundSettings::VOLUME_MAX`). `Some` while a
    /// volume flash is on screen, `None` otherwise. Driven by
    /// `gr_overlay::Overlay::flash_volume`.
    pub volume: Option<u8>,
}

/// Error returned by [`OverlayPresenter`] / [`TargetGeometry`] implementations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayError {
    /// [`TargetGeometry::screen_rect`] could not resolve the capture target.
    Geometry(String),
    /// Presenter could not show / update / hide the overlay window.
    Presenter(String),
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Geometry(message) => write!(f, "overlay geometry error: {message}"),
            Self::Presenter(message) => write!(f, "overlay presenter error: {message}"),
        }
    }
}

impl std::error::Error for OverlayError {}

/// Backend-agnostic overlay renderer. The composition root picks the
/// concrete adapter (`gr-overlay-external` today) and injects it into
/// `gr-overlay`.
pub trait OverlayPresenter: Send + Sync {
    /// Ensures the presenter's window exists (created but not shown).
    /// Called once when a session starts so that session's first `show()`
    /// does not pay window-creation latency.
    fn prepare(&self) -> Result<(), OverlayError>;
    /// Show or re-place the overlay window at `placement` with `scene`.
    fn show(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError>;
    /// Update the overlay window in place (no re-placement).
    fn update(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError>;
    /// Hide the overlay window. The window itself is kept alive so it can be
    /// shown again cheaply — use [`OverlayPresenter::close`] to tear it down.
    fn hide(&self) -> Result<(), OverlayError>;
    /// Tears the presenter's window down entirely. Called once a session
    /// ends so an idle app does not keep a hidden renderer resident.
    fn close(&self) -> Result<(), OverlayError>;
    /// Toggles interactive ROI-edit mode: `true` makes the overlay clickable
    /// (dragging ROI corners/bodies) instead of click-through, and shows
    /// drag handles regardless of the `show_rois` setting; `false` restores
    /// normal click-through display. No-op for presenters that don't
    /// support interactive editing.
    fn set_roi_edit_mode(&self, enabled: bool) -> Result<(), OverlayError>;
    /// Publishes the lifecycle generation that asynchronous renderer
    /// failures must carry back to the orchestrator.
    ///
    /// `gr-overlay` increments this value on every renderer lifecycle
    /// boundary (session start/stop, fail-closed, and recovery from an
    /// asynchronous render failure). A failure reported for an older
    /// generation belongs to a retired frame or session and must be
    /// discarded instead of replacing the current state. Presenters that
    /// never report asynchronous failures can keep the default no-op.
    ///
    /// Implementations must only record the value. This is called while the
    /// orchestrator holds its state lock, so it must not wait on the
    /// renderer thread or issue a synchronous presenter command.
    fn set_lifecycle_generation(&self, _generation: u64) -> Result<(), OverlayError> {
        Ok(())
    }
}

/// Resolves a [`CaptureTarget`] to its current screen-space pixel rect.
pub trait TargetGeometry: Send + Sync {
    /// Returns the live geometry of `target` in pixels.
    fn screen_rect(&self, target: &CaptureTarget) -> Result<PixelRect, OverlayError>;
}

/// One active ROI as seen by the overlay: its projection spec plus whatever
/// per-ROI guide data the overlay draws on top of the box.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveRoi {
    /// Human-readable ROI label (matches `RoiPreset::name`).
    pub name: String,
    /// Projection spec, resolved to pixels by the overlay against the live
    /// capture-target geometry.
    pub spec: RoiSpec,
    /// **Enabled** center-line bands only, mirroring
    /// [`crate::CenterLineFilter::is_active`] — a disabled band is preserved in
    /// the preset but takes no part in the gate, so drawing it would be a lie.
    /// Empty when the ROI configures no filter.
    pub bands: Vec<CenterLineBand>,
}

/// Source of the currently-active ROIs for the overlay window. Typically
/// the active pack's [`crate::Preset::rois`] plus their [`crate::RoiSpec`].
pub trait OverlayRoiSource: Send + Sync {
    /// Snapshot of the active ROIs at this instant.
    fn active_rois(&self) -> Vec<ActiveRoi>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_covers_every_error_variant() {
        assert_eq!(
            OverlayError::Geometry("closed".into()).to_string(),
            "overlay geometry error: closed"
        );
        assert_eq!(
            OverlayError::Presenter("unavailable".into()).to_string(),
            "overlay presenter error: unavailable"
        );
    }
}
