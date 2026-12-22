use std::sync::Arc;

use gr_core::{OverlayError, OverlayRoi, OverlayScene, PixelRect, SubtitleSource};

use crate::controller::Inner;

const BRANDING: &str = "GameReader 2.0";
const MINIMIZED_COORDINATE: i32 = -32_000;

pub(crate) struct ResolvedFrame {
    pub(crate) placement: PixelRect,
    pub(crate) scene: OverlayScene,
}

impl ResolvedFrame {
    pub(crate) fn is_minimized(&self) -> bool {
        self.placement.x <= MINIMIZED_COORDINATE || self.placement.y <= MINIMIZED_COORDINATE
    }
}

impl Inner {
    pub(crate) async fn resolve_frame(&self) -> Result<ResolvedFrame, OverlayError> {
        let target = self
            .session_target
            .clone()
            .ok_or_else(|| OverlayError::Geometry("no active capture target".into()))?;
        let geometry = Arc::clone(&self.deps.geometry);
        let placement = tokio::task::spawn_blocking(move || geometry.screen_rect(&target))
            .await
            .map_err(|error| OverlayError::Geometry(format!("geometry task failed: {error}")))??;

        let branding = self.settings.show_branding.then(|| BRANDING.to_owned());
        let show_bands = self.settings.show_center_lines;
        let rois = if (self.settings.show_rois || self.edit_mode)
            && self.session_source == Some(SubtitleSource::Ocr)
        {
            self.deps
                .rois
                .active_rois()
                .into_iter()
                .map(|roi| OverlayRoi {
                    name: roi.name,
                    rect: roi.spec.to_pixels(placement.width, placement.height),
                    // Bands are drawn inside the ROI box, so they are only
                    // reachable while `show_rois` is on.
                    bands: if show_bands { roi.bands } else { Vec::new() },
                })
                .collect()
        } else {
            Vec::new()
        };
        let scene = OverlayScene {
            branding,
            rois,
            target_width: placement.width,
            target_height: placement.height,
            volume: self.current_volume,
        };
        Ok(ResolvedFrame { placement, scene })
    }

    /// Frame to paint the volume OSD on. Nothing but the OSD value differs from
    /// what is already on screen, so when a frame is presented its retained
    /// placement + scene are reused — the tracker refreshes them every tick, and
    /// [`Self::resolve_frame`] would otherwise pay a blocking Win32 geometry
    /// query plus a full ROI re-projection on every volume keypress.
    pub(crate) async fn resolve_osd_frame(&self) -> Result<ResolvedFrame, OverlayError> {
        match (self.presented, self.last_placement, self.last_scene.clone()) {
            (true, Some(placement), Some(scene)) => Ok(ResolvedFrame { placement, scene }),
            _ => self.resolve_frame().await,
        }
    }

    pub(crate) fn show_frame(&mut self, frame: ResolvedFrame) -> Result<(), OverlayError> {
        self.deps.presenter.show(frame.placement, &frame.scene)?;
        self.record_frame(frame);
        Ok(())
    }

    pub(crate) fn update_frame(
        &mut self,
        frame: ResolvedFrame,
        force: bool,
    ) -> Result<(), OverlayError> {
        if !self.presented {
            return self.show_frame(frame);
        }
        if force
            || self.last_placement.as_ref() != Some(&frame.placement)
            || self.last_scene.as_ref() != Some(&frame.scene)
        {
            self.deps.presenter.update(frame.placement, &frame.scene)?;
            self.record_frame(frame);
        }
        Ok(())
    }

    pub(crate) fn suspend_for_minimized(&mut self) -> Result<(), OverlayError> {
        if self.presented {
            self.deps.presenter.hide()?;
        }
        self.clear_frame();
        Ok(())
    }

    pub(crate) fn hide_best_effort(&mut self, reason: &'static str) {
        if self.presented {
            if let Err(error) = self.deps.presenter.hide() {
                tracing::warn!(%error, reason, "overlay hide failed");
            }
        }
        self.clear_frame();
    }

    /// Tears the presenter's window down entirely, regardless of whether it
    /// was ever shown this session (`prepare()` creates it up front). Called
    /// once per session end so an idle app does not keep a hidden renderer
    /// resident.
    pub(crate) fn close_best_effort(&mut self, reason: &'static str) {
        if let Err(error) = self.deps.presenter.close() {
            tracing::warn!(%error, reason, "overlay close failed");
        }
        self.clear_frame();
    }

    pub(crate) fn fail_closed(&mut self, error: OverlayError, operation: &'static str) {
        tracing::warn!(%error, operation, "overlay operation failed");
        // Retire the lifecycle before publishing/failing closed. The presenter
        // tags any still-executing command with the old generation, so a slow
        // setup that was already in flight cannot reveal a stale window after
        // this failure. The explicit hide runs in the new generation, which
        // also drops the old renderer on the renderer thread.
        self.begin_generation();
        self.publish_failure(&error);
        // Not gated on `presented`: a show can time out after the presenter
        // already made the window visible without the controller recording the
        // frame. Sending the new-generation hide unconditionally retires that
        // window instead of leaving it on screen until the user retries.
        if let Err(hide_error) = self.deps.presenter.hide() {
            tracing::warn!(%hide_error, operation, "overlay cleanup hide failed");
        }
        self.clear_frame();
        self.visible = false;
        self.stop_tracker();
        self.cancel_osd();
        if self.edit_mode {
            self.edit_mode = false;
            let _ = self.deps.presenter.set_roi_edit_mode(false);
        }
    }

    fn record_frame(&mut self, frame: ResolvedFrame) {
        self.presented = true;
        self.last_placement = Some(frame.placement);
        self.last_scene = Some(frame.scene);
    }
}
