use gr_core::OverlaySettings;

use crate::Overlay;

impl Overlay {
    pub async fn settings_changed(&self, settings: OverlaySettings) {
        let mut inner = self.0.lock().await;
        // Every toggle that feeds `resolve_frame`'s scene must be listed here —
        // the early return below skips the repaint otherwise, and the change
        // would not show until the next 250ms tracker tick.
        let scene_changed = inner.settings.show_branding != settings.show_branding
            || inner.settings.show_rois != settings.show_rois
            || inner.settings.show_center_lines != settings.show_center_lines;
        inner.settings = settings;

        if !inner.settings.enabled {
            inner.stop_tracker();
            inner.cancel_osd();
            inner.hide_best_effort("overlay disabled");
            inner.visible = false;
            inner.publish_state(gr_core::OverlayRuntimeState::Idle);
            return;
        }

        if !inner.settings.show_volume && !inner.visible && inner.osd_hide.is_some() {
            inner.cancel_osd();
            inner.hide_best_effort("volume OSD disabled");
            return;
        }

        let transient = !inner.visible && inner.presented && inner.osd_hide.is_some();
        if !scene_changed || (!inner.visible && !transient) {
            return;
        }

        let frame = match inner.resolve_frame().await {
            Ok(frame) => frame,
            Err(error) => {
                if inner.visible {
                    inner.fail_closed(error, "settings geometry");
                } else {
                    tracing::warn!(%error, "volume OSD settings update failed");
                    inner.fail_closed(error, "volume OSD settings geometry");
                }
                return;
            }
        };
        if frame.is_minimized() {
            if let Err(error) = inner.suspend_for_minimized() {
                if inner.visible {
                    inner.fail_closed(error, "settings presenter");
                } else {
                    tracing::warn!(%error, "volume OSD settings hide failed");
                    inner.fail_closed(error, "volume OSD settings hide");
                }
            } else if transient {
                inner.cancel_osd();
            }
            return;
        }
        if let Err(error) = inner.update_frame(frame, true) {
            if inner.visible {
                inner.fail_closed(error, "settings presenter");
            } else {
                tracing::warn!(%error, "volume OSD settings update failed");
                inner.fail_closed(error, "volume OSD settings update");
            }
        }
    }
}
