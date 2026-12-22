use gr_overlay::Overlay;
use gr_overlay_external::{OverlayFailureSink, OverlayRenderFailure};
use std::sync::Arc;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

/// Non-blocking bridge from the overlay renderer thread to the asynchronous
/// overlay controller.
///
/// The presenter's failure sink runs on the dedicated renderer thread. Calling
/// `Overlay::handle_renderer_failure` there directly would deadlock the first
/// time the handler needed a presenter command (the presenter blocks until the
/// same thread acknowledges). The sink therefore only enqueues, and [`run`]
/// applies the failure on the Tauri runtime.
pub(crate) fn channel() -> (OverlayFailureSink, UnboundedReceiver<OverlayRenderFailure>) {
    let (tx, rx) = unbounded_channel();
    let sink: OverlayFailureSink = Arc::new(move |failure| {
        // A closed receiver means the app is shutting down; dropping the
        // failure is correct and must not block the renderer thread.
        let _ = tx.send(failure);
    });
    (sink, rx)
}

/// Applies renderer failures to the current overlay lifecycle.
///
/// Runs until the presenter is dropped (all senders gone), which happens when
/// the app exits or the managed overlay is replaced.
pub(crate) async fn run(overlay: Overlay, mut failures: UnboundedReceiver<OverlayRenderFailure>) {
    while let Some(failure) = failures.recv().await {
        overlay
            .handle_renderer_failure(failure.generation, failure.error)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use gr_core::{
        ActiveRoi, CaptureTarget, OverlayError, OverlayOperationalStatus, OverlayPresenter,
        OverlayRecoveryAction, OverlayRoiSource, OverlayRuntimeState, OverlayScene,
        OverlaySettings, OverlayStatusSink, PixelRect, SubtitleSource, TargetGeometry,
    };
    use gr_overlay::OverlayDeps;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

    use super::*;

    #[derive(Default)]
    struct NoopPresenter {
        generation: AtomicU64,
        shows: AtomicUsize,
    }

    impl OverlayPresenter for NoopPresenter {
        fn prepare(&self) -> Result<(), OverlayError> {
            Ok(())
        }

        fn show(&self, _placement: PixelRect, _scene: &OverlayScene) -> Result<(), OverlayError> {
            self.shows.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn update(&self, _placement: PixelRect, _scene: &OverlayScene) -> Result<(), OverlayError> {
            Ok(())
        }

        fn hide(&self) -> Result<(), OverlayError> {
            Ok(())
        }

        fn close(&self) -> Result<(), OverlayError> {
            Ok(())
        }

        fn set_roi_edit_mode(&self, _enabled: bool) -> Result<(), OverlayError> {
            Ok(())
        }

        fn set_lifecycle_generation(&self, generation: u64) -> Result<(), OverlayError> {
            self.generation.store(generation, Ordering::SeqCst);
            Ok(())
        }
    }

    struct FixedGeometry;

    impl TargetGeometry for FixedGeometry {
        fn screen_rect(&self, _target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
            Ok(PixelRect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            })
        }
    }

    struct NoRois;

    impl OverlayRoiSource for NoRois {
        fn active_rois(&self) -> Vec<ActiveRoi> {
            Vec::new()
        }
    }

    struct ChannelStatus(UnboundedSender<OverlayOperationalStatus>);

    impl OverlayStatusSink for ChannelStatus {
        fn publish(&self, status: OverlayOperationalStatus) {
            let _ = self.0.send(status);
        }
    }

    #[tokio::test]
    async fn a_renderer_failure_relayed_from_the_presenter_thread_reaches_the_controller() {
        let (status_tx, mut status_rx) = unbounded_channel();
        let (failure_sink, failure_rx) = channel();
        let presenter = Arc::new(NoopPresenter::default());
        let overlay = Overlay::new(
            OverlayDeps {
                presenter: presenter.clone(),
                geometry: Arc::new(FixedGeometry),
                rois: Arc::new(NoRois),
                status: Arc::new(ChannelStatus(status_tx)),
            },
            OverlaySettings::default(),
        );
        overlay
            .session_started(CaptureTarget::Primary, SubtitleSource::Ocr)
            .await;
        assert!(overlay.toggle().await.expect("initial show"));
        tokio::time::timeout(
            Duration::from_secs(2),
            drain_until(&mut status_rx, OverlayRuntimeState::Visible),
        )
        .await
        .expect("initial show status");

        tokio::spawn(run(overlay.clone(), failure_rx));
        failure_sink(OverlayRenderFailure {
            generation: presenter.generation.load(Ordering::SeqCst),
            error: OverlayError::Presenter(
                "the overlay frame could not be presented: swap failed".into(),
            ),
        });

        let failed = tokio::time::timeout(
            Duration::from_secs(2),
            drain_until(&mut status_rx, OverlayRuntimeState::Failed),
        )
        .await
        .expect("the relay must not block the renderer thread");
        assert_eq!(failed.recovery, Some(OverlayRecoveryAction::Retry));
        assert!(failed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("swap failed")));

        // Retry through the same controller instance the frontend calls.
        let shows_before = presenter.shows.load(Ordering::SeqCst);
        assert!(overlay.toggle().await.expect("first retry shows"));
        assert_eq!(presenter.shows.load(Ordering::SeqCst), shows_before + 1);
    }

    async fn drain_until(
        status_rx: &mut UnboundedReceiver<OverlayOperationalStatus>,
        state: OverlayRuntimeState,
    ) -> OverlayOperationalStatus {
        loop {
            let status = status_rx
                .recv()
                .await
                .expect("status channel closed before the expected state");
            if status.state == state {
                return status;
            }
        }
    }
}
