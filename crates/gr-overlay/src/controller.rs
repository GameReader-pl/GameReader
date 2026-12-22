use std::fmt;
use std::sync::Arc;

use gr_core::{
    CaptureTarget, OverlayError, OverlayOperationalStatus, OverlayPresenter, OverlayRecoveryAction,
    OverlayRoiSource, OverlayRuntimeState, OverlayScene, OverlaySettings, OverlayStatusSink,
    PixelRect, SubtitleSource, TargetGeometry,
};
use tokio::sync::{watch, Mutex};
use tokio::task::JoinHandle;

pub struct OverlayDeps {
    pub presenter: Arc<dyn OverlayPresenter>,
    pub geometry: Arc<dyn TargetGeometry>,
    pub rois: Arc<dyn OverlayRoiSource>,
    /// Retained operational status; the composition root forwards it to the
    /// frontend through a snapshot command and an event.
    pub status: Arc<dyn OverlayStatusSink>,
}

impl fmt::Debug for OverlayDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OverlayDeps").finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct Overlay(pub(crate) Arc<Mutex<Inner>>);

impl fmt::Debug for Overlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Overlay").finish()
    }
}

pub(crate) struct Inner {
    pub(crate) visible: bool,
    pub(crate) presented: bool,
    pub(crate) settings: OverlaySettings,
    pub(crate) deps: OverlayDeps,
    pub(crate) session_target: Option<CaptureTarget>,
    pub(crate) session_source: Option<SubtitleSource>,
    pub(crate) tracker_stop: Option<watch::Sender<bool>>,
    pub(crate) tracker_generation: u64,
    pub(crate) osd_hide: Option<JoinHandle<()>>,
    pub(crate) osd_generation: u64,
    pub(crate) last_placement: Option<PixelRect>,
    pub(crate) last_scene: Option<OverlayScene>,
    /// Volume currently shown by the transient OSD (`0..=SoundSettings::VOLUME_MAX`).
    /// Committed by [`Overlay::flash_volume`] only once the OSD is actually on
    /// screen, and cleared by [`Inner::cancel_osd`].
    pub(crate) current_volume: Option<u8>,
    /// Interactive ROI-edit mode — see [`Overlay::toggle_roi_edit_mode`].
    /// While `true`, ROIs are drawn (and draggable) regardless of
    /// `settings.show_rois`.
    pub(crate) edit_mode: bool,
    /// Renderer lifecycle generation. Advanced on every session boundary,
    /// fail-closed transition, and asynchronous renderer failure; every
    /// presenter command and asynchronous failure carries it so a late
    /// callback from a retired window cannot replace the current state.
    pub(crate) generation: u64,
}

impl Inner {
    pub(crate) fn stop_tracker(&mut self) {
        self.tracker_generation = self.tracker_generation.wrapping_add(1);
        if let Some(stop) = self.tracker_stop.take() {
            let _ = stop.send(true);
        }
    }

    /// Retires the volume OSD: cancels its expiry timer *and* drops the value
    /// it was showing. Clearing both here is what keeps a stale volume from
    /// riding along on the scenes the tracker resolves afterwards, no matter
    /// which of this type's many callers ends the OSD.
    pub(crate) fn cancel_osd(&mut self) {
        self.osd_generation = self.osd_generation.wrapping_add(1);
        self.current_volume = None;
        if let Some(handle) = self.osd_hide.take() {
            handle.abort();
        }
    }

    pub(crate) fn clear_frame(&mut self) {
        self.presented = false;
        self.last_placement = None;
        self.last_scene = None;
    }

    /// Starts a new renderer lifecycle. Both the controller and the presenter
    /// advance together: the presenter tags every later command and every
    /// asynchronous failure with this generation, so commands/failures from
    /// the previous window are discarded instead of mutating the new one.
    ///
    /// This is a local assignment in the presenter (no renderer round trip),
    /// which is why it is safe to call while holding the controller lock.
    pub(crate) fn begin_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        if let Err(error) = self
            .deps
            .presenter
            .set_lifecycle_generation(self.generation)
        {
            tracing::warn!(
                %error,
                generation = self.generation,
                "failed to publish overlay lifecycle generation"
            );
        }
        self.generation
    }

    /// Publishes a non-failure state transition.
    pub(crate) fn publish_state(&self, state: OverlayRuntimeState) {
        self.deps
            .status
            .publish(OverlayOperationalStatus::new(state));
    }

    /// Publishes a failure with the recovery action appropriate to its source.
    ///
    /// Geometry failures mean the chosen portal source cannot be mapped into
    /// X11 space (window/virtual source, stale handle, or an unprovable
    /// monitor layout), so the only real recovery is choosing a monitor
    /// again. Presenter failures are transient window/GL problems and can be
    /// retried without discarding the capture source.
    pub(crate) fn publish_failure(&self, error: &OverlayError) {
        let recovery = match error {
            OverlayError::Geometry(_) => OverlayRecoveryAction::SelectMonitorSource,
            OverlayError::Presenter(_) => OverlayRecoveryAction::Retry,
        };
        self.deps.status.publish(OverlayOperationalStatus::failed(
            error.to_string(),
            recovery,
        ));
    }
}

impl Overlay {
    pub fn new(deps: OverlayDeps, settings: OverlaySettings) -> Self {
        deps.status
            .publish(OverlayOperationalStatus::new(OverlayRuntimeState::Idle));
        Self(Arc::new(Mutex::new(Inner {
            visible: false,
            presented: false,
            settings,
            deps,
            session_target: None,
            session_source: None,
            tracker_stop: None,
            tracker_generation: 0,
            osd_hide: None,
            osd_generation: 0,
            last_placement: None,
            last_scene: None,
            current_volume: None,
            edit_mode: false,
            generation: 0,
        })))
    }

    /// Toggles interactive ROI-edit mode. `true`/`Ok(true)` return means the
    /// overlay is now interactive: it forces itself visible (regardless of
    /// `settings.show_rois`) and draggable, so the user can drag ROI corners
    /// directly over the game. `Ok(false)` on the way out just drops back to
    /// normal click-through display — it does not hide the overlay, so a
    /// user who also wants it gone presses the ordinary overlay toggle.
    ///
    /// Ignored (returns `Ok(false)` without touching `edit_mode`) when the
    /// overlay is disabled, no session is active, or the active session is
    /// HOOK — HOOK has no ROI/preset concept to edit.
    pub async fn toggle_roi_edit_mode(&self) -> Result<bool, OverlayError> {
        let mut inner = self.0.lock().await;
        if !inner.settings.enabled {
            tracing::info!(reason = "disabled", "roi edit mode toggle ignored");
            return Ok(false);
        }
        if inner.session_target.is_none() || inner.session_source != Some(SubtitleSource::Ocr) {
            tracing::info!(
                reason = "no_active_ocr_session",
                "roi edit mode toggle ignored"
            );
            return Ok(false);
        }

        if inner.edit_mode {
            inner.edit_mode = false;
            if let Err(error) = inner.deps.presenter.set_roi_edit_mode(false) {
                tracing::warn!(%error, "failed to leave roi edit mode");
                inner.fail_closed(error.clone(), "leave roi edit mode");
                return Err(error);
            }
            // Refresh so the ROI boxes disappear again if `show_rois` is off.
            if inner.visible {
                match inner.resolve_frame().await {
                    Ok(frame) => {
                        if let Err(error) = inner.update_frame(frame, true) {
                            tracing::warn!(%error, "failed to refresh overlay after roi edit mode");
                            inner.fail_closed(error.clone(), "roi edit mode repaint");
                            return Err(error);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to resolve overlay frame");
                        inner.fail_closed(error.clone(), "roi edit mode geometry");
                        return Err(error);
                    }
                }
            }
            return Ok(false);
        }

        inner.edit_mode = true;
        if let Err(error) = inner.deps.presenter.set_roi_edit_mode(true) {
            tracing::warn!(%error, "failed to enter roi edit mode");
            inner.fail_closed(error.clone(), "enter roi edit mode");
            return Err(error);
        }
        let frame = match inner.resolve_frame().await {
            Ok(frame) => frame,
            Err(error) => {
                inner.fail_closed(error.clone(), "roi edit mode geometry");
                return Err(error);
            }
        };
        if frame.is_minimized() {
            if let Err(error) = inner.suspend_for_minimized() {
                inner.fail_closed(error.clone(), "roi edit mode minimize");
                return Err(error);
            }
        } else if let Err(error) = inner.show_frame(frame) {
            inner.fail_closed(error.clone(), "roi edit mode show");
            return Err(error);
        }
        if !inner.visible {
            inner.visible = true;
            inner.cancel_osd();
            inner.start_tracker(self.clone());
        }
        inner.publish_state(OverlayRuntimeState::Visible);
        Ok(true)
    }

    pub async fn toggle(&self) -> Result<bool, OverlayError> {
        let mut inner = self.0.lock().await;
        if !inner.settings.enabled {
            tracing::info!(reason = "disabled", "overlay toggle ignored");
            return Ok(false);
        }
        if inner.session_target.is_none() {
            tracing::info!(reason = "no_active_session", "overlay toggle ignored");
            return Ok(false);
        }

        if inner.visible {
            let hidden = inner.deps.presenter.hide();
            inner.visible = false;
            inner.clear_frame();
            inner.stop_tracker();
            inner.cancel_osd();
            if let Err(error) = hidden {
                inner.begin_generation();
                inner.publish_failure(&error);
                return Err(error);
            }
            inner.publish_state(OverlayRuntimeState::Idle);
            return Ok(false);
        }

        let frame = match inner.resolve_frame().await {
            Ok(frame) => frame,
            Err(error) => {
                inner.publish_failure(&error);
                return Err(error);
            }
        };
        if frame.is_minimized() {
            if let Err(error) = inner.suspend_for_minimized() {
                inner.fail_closed(error.clone(), "toggle minimized");
                return Err(error);
            }
            inner.publish_state(OverlayRuntimeState::Idle);
        } else {
            if let Err(error) = inner.show_frame(frame) {
                // The presenter may have timed out or built a renderer it
                // could not show. Advance the lifecycle before publishing the
                // failure so a late command/callback cannot latch Visible.
                inner.fail_closed(error.clone(), "toggle show");
                return Err(error);
            }
            inner.publish_state(OverlayRuntimeState::Visible);
        }
        inner.visible = true;
        inner.cancel_osd();
        inner.start_tracker(self.clone());
        Ok(true)
    }

    pub async fn session_started(&self, target: CaptureTarget, source: SubtitleSource) {
        let mut inner = self.0.lock().await;
        inner.begin_generation();
        inner.stop_tracker();
        inner.cancel_osd();
        inner.hide_best_effort("session replaced");
        inner.visible = false;
        if inner.edit_mode {
            inner.edit_mode = false;
            let _ = inner.deps.presenter.set_roi_edit_mode(false);
        }
        inner.session_target = Some(target);
        inner.session_source = Some(source);
        // Create the presenter's window up front so this session's first
        // `show()` doesn't pay window-creation latency.
        match inner.deps.presenter.prepare() {
            Ok(()) => inner.publish_state(OverlayRuntimeState::Idle),
            Err(error) => {
                tracing::warn!(%error, "overlay prepare failed");
                inner.fail_closed(error, "prepare");
            }
        }
    }

    pub async fn session_stopped(&self) {
        let mut inner = self.0.lock().await;
        inner.begin_generation();
        inner.stop_tracker();
        inner.cancel_osd();
        if inner.edit_mode {
            inner.edit_mode = false;
            let _ = inner.deps.presenter.set_roi_edit_mode(false);
        }
        inner.close_best_effort("session stopped");
        inner.visible = false;
        inner.session_target = None;
        inner.session_source = None;
        inner.publish_state(OverlayRuntimeState::Idle);
    }

    /// Handles an asynchronous renderer failure reported by the presenter.
    ///
    /// The presenter has already retired the broken window before calling its
    /// failure sink. This method mirrors that state in the orchestrator —
    /// clearing visibility, trackers, the volume OSD, and edit mode — and
    /// advances the lifecycle generation so duplicate/late failures from the
    /// retired renderer are ignored. It deliberately performs no presenter
    /// call: the callback runs on the renderer thread, and issuing a blocking
    /// command from it would deadlock the event loop. The retained failure
    /// stays published until a real `toggle` (the frontend's Retry) starts the
    /// next generation and shows a fresh window.
    pub async fn handle_renderer_failure(&self, generation: u64, error: OverlayError) {
        let mut inner = self.0.lock().await;
        if generation != inner.generation {
            tracing::debug!(
                generation,
                current = inner.generation,
                %error,
                "ignoring overlay render failure from a retired generation"
            );
            return;
        }

        tracing::warn!(
            generation,
            %error,
            "overlay renderer failed; clearing visible state and retaining the failure for retry"
        );
        inner.begin_generation();
        inner.visible = false;
        inner.clear_frame();
        inner.stop_tracker();
        inner.cancel_osd();
        inner.edit_mode = false;
        inner.publish_failure(&error);
    }

    /// Test-only view of what was last handed to the presenter. Production
    /// code reads the scene off the presenter's own state instead.
    #[cfg(test)]
    pub(crate) async fn current_scene(&self) -> Option<OverlayScene> {
        let inner = self.0.lock().await;
        if inner.presented {
            inner.last_scene.clone()
        } else {
            None
        }
    }
}
