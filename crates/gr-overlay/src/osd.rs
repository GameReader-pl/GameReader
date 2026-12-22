use std::time::Duration;

use crate::Overlay;

const OSD_DURATION: Duration = Duration::from_secs(2);

impl Overlay {
    /// Flashes the on-screen volume OSD for a fixed duration. The value rides
    /// along on the resolved scene until it is retired, so callers never have
    /// to set and clear it themselves — and the "is the OSD enabled" decision
    /// stays here, with the rest of overlay policy.
    ///
    /// Works in both overlay states: when the surface is hidden the flash
    /// temporarily shows it, and when the user has toggled the overlay
    /// persistently visible the scene is simply repainted in place. Only the
    /// former hides again when the timer expires.
    pub async fn flash_volume(&self, volume: u8) {
        let mut inner = self.0.lock().await;
        if !inner.settings.enabled || !inner.settings.show_volume || inner.session_target.is_none()
        {
            return;
        }
        // Retire whatever OSD is already up — including its value, which is
        // committed to `Inner` below only once this flash is really painted, so
        // a failure here cannot leave a stale volume on later scenes.
        inner.cancel_osd();

        let mut frame = match inner.resolve_osd_frame().await {
            Ok(frame) => frame,
            Err(error) => {
                tracing::warn!(%error, "volume OSD geometry failed");
                inner.fail_closed(error, "volume OSD geometry");
                return;
            }
        };
        if frame.is_minimized() {
            if let Err(error) = inner.suspend_for_minimized() {
                tracing::warn!(%error, "volume OSD hide failed");
                inner.fail_closed(error, "volume OSD minimize");
            }
            return;
        }
        frame.scene.volume = Some(volume);
        let painted = if inner.visible {
            inner.update_frame(frame, false)
        } else {
            inner.show_frame(frame)
        };
        if let Err(error) = painted {
            tracing::warn!(%error, "volume OSD show failed");
            inner.fail_closed(error, "volume OSD show");
            return;
        }

        inner.current_volume = Some(volume);
        let generation = inner.osd_generation;
        let deadline = tokio::time::Instant::now() + OSD_DURATION;
        let overlay = self.clone();
        inner.osd_hide = Some(tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            overlay.hide_osd(generation).await;
        }));
    }

    async fn hide_osd(&self, generation: u64) {
        let mut inner = self.0.lock().await;
        if inner.osd_generation != generation {
            return;
        }
        inner.osd_hide = None;
        inner.current_volume = None;
        if !inner.visible {
            inner.hide_best_effort("volume OSD expired");
            return;
        }
        // The surface stays up because the user asked for it; just repaint it
        // without the OSD instead of hiding it out from under them.
        match inner.resolve_osd_frame().await {
            Ok(mut frame) => {
                frame.scene.volume = None;
                if let Err(error) = inner.update_frame(frame, false) {
                    tracing::warn!(%error, "volume OSD retire repaint failed");
                    inner.fail_closed(error, "volume OSD retire repaint");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "volume OSD retire geometry failed");
                inner.fail_closed(error, "volume OSD retire geometry");
            }
        }
    }
}
