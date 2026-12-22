//! Tauri commands for the OCR capture-target picker. The platform facade
//! decides whether this is direct Win32 enumeration (Windows) or empty lists
//! plus the system portal picker (Linux). `get_capture_target_info` resolves
//! fresh geometry for either kind of target.

use gr_core::{CaptureDeviceInfo, CaptureTarget, CaptureTargetInfo, MonitorInfo, WindowInfo};
use tauri::State;

use crate::portal_lifecycle::PortalSessionLifecycle;
use crate::session_events::SharedSession;

#[tauri::command]
#[specta::specta]
#[tracing::instrument]
pub async fn list_windows() -> Result<Vec<WindowInfo>, String> {
    tokio::task::spawn_blocking(gr_os::list_windows)
        .await
        .map_err(|e| format!("list_windows: blocking join failed: {e}"))?
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument]
pub async fn list_monitors() -> Result<Vec<MonitorInfo>, String> {
    tokio::task::spawn_blocking(gr_os::list_monitors)
        .await
        .map_err(|e| format!("list_monitors: blocking join failed: {e}"))?
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument]
pub async fn list_capture_devices() -> Result<Vec<CaptureDeviceInfo>, String> {
    tokio::task::spawn_blocking(gr_os::list_capture_devices)
        .await
        .map_err(|e| format!("list_capture_devices: blocking join failed: {e}"))?
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument]
pub async fn get_capture_target_info(target: CaptureTarget) -> Result<CaptureTargetInfo, String> {
    // A capture card is opened to read its size; keep that off the (few)
    // async workers.
    tokio::task::spawn_blocking(move || {
        gr_os::target_info(&target).map_err(|e| format!("capture target info failed: {e}"))
    })
    .await
    .map_err(|e| format!("get_capture_target_info: blocking join failed: {e}"))?
}

/// The command body behind [`select_portal_capture_target`], kept separate so
/// the shared-session probe and transition gate are exercised by unit tests
/// without a Tauri app handle.
async fn select_source(
    session: &SharedSession,
    lifecycle: &PortalSessionLifecycle,
) -> Result<CaptureTarget, String> {
    lifecycle
        .select_idle_source(|| async { session.lock().await.is_some() })
        .await
}

/// Opens the system ScreenCast source picker and keeps the authorized stream.
/// The returned opaque target is passed unchanged to session start/preview.
///
/// The lifecycle holds the shared start/stop transition across the whole
/// picker and re-checks the session under it. That keeps an idle-admitted
/// picker from replacing a source a concurrent start has already consumed.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(session, lifecycle))]
pub async fn select_portal_capture_target(
    session: State<'_, SharedSession>,
    lifecycle: State<'_, PortalSessionLifecycle>,
) -> Result<CaptureTarget, String> {
    select_source(session.inner(), lifecycle.inner()).await
}

/// The command body behind [`close_portal_capture_target`]; see
/// [`select_source`] for why it is a separate function.
async fn close_source(
    id: &str,
    session: &SharedSession,
    lifecycle: &PortalSessionLifecycle,
) -> Result<(), String> {
    lifecycle
        .close_idle_source(id, || async { session.lock().await.is_some() })
        .await
}

/// Releases an **idle** portal source selected by
/// `select_portal_capture_target`. A consumed session handle is released by the
/// native lifecycle instead; this command rejects while a session is active.
///
/// Like the picker, the exact-ID close runs inside the shared start/stop
/// transition, so it can never race provider shutdown or a newly accepted
/// session's consumed handle.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(session, lifecycle))]
pub async fn close_portal_capture_target(
    id: String,
    session: State<'_, SharedSession>,
    lifecycle: State<'_, PortalSessionLifecycle>,
) -> Result<(), String> {
    close_source(&id, session.inner(), lifecycle.inner()).await
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::portal_lifecycle::{PortalPlatform, PortalRelease, PortalReleaseSink};
    use crate::session_events::new_shared_session;

    #[derive(Default)]
    struct FakePlatform {
        select_calls: AtomicUsize,
        close_calls: AtomicUsize,
    }

    impl PortalPlatform for FakePlatform {
        fn select(
            &self,
        ) -> Pin<Box<dyn Future<Output = Result<CaptureTarget, String>> + Send + '_>> {
            self.select_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                Ok(CaptureTarget::Portal {
                    id: "portal-2".to_owned(),
                    name: "Monitor".to_owned(),
                })
            })
        }

        fn close_idle<'a>(
            &'a self,
            _id: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
            self.close_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }

        fn release<'a>(
            &'a self,
            _id: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>> {
            Box::pin(async { Ok(true) })
        }
    }

    struct NoopSink;

    impl PortalReleaseSink for NoopSink {
        fn released(&self, _release: &PortalRelease, _reason: &'static str) {}
    }

    fn lifecycle(platform: Arc<FakePlatform>) -> PortalSessionLifecycle {
        PortalSessionLifecycle::with_parts(platform, Arc::new(NoopSink))
    }

    fn admission_target() -> CaptureTarget {
        CaptureTarget::Portal {
            id: "portal-1".to_owned(),
            name: "Monitor".to_owned(),
        }
    }

    #[tokio::test]
    async fn idle_picker_and_close_run_through_the_lifecycle_transition() {
        let platform = Arc::new(FakePlatform::default());
        let lifecycle = lifecycle(platform.clone());
        let session = new_shared_session();

        let selected = select_source(&session, &lifecycle)
            .await
            .expect("idle picker succeeds");
        assert!(matches!(selected, CaptureTarget::Portal { .. }));
        close_source("portal-1", &session, &lifecycle)
            .await
            .expect("idle close succeeds");
        assert_eq!(platform.select_calls.load(Ordering::SeqCst), 1);
        assert_eq!(platform.close_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn command_boundary_uses_the_shared_transition_and_session_probe() {
        use tauri::Manager;

        let platform = Arc::new(FakePlatform::default());
        let app = tauri::test::mock_app();
        app.manage(new_shared_session());
        app.manage(lifecycle(platform.clone()));

        let selected = select_portal_capture_target(
            app.state::<SharedSession>(),
            app.state::<PortalSessionLifecycle>(),
        )
        .await
        .expect("idle command opens the picker");
        assert!(matches!(selected, CaptureTarget::Portal { .. }));
        close_portal_capture_target(
            "portal-1".to_owned(),
            app.state::<SharedSession>(),
            app.state::<PortalSessionLifecycle>(),
        )
        .await
        .expect("idle command closes the source");

        let lifecycle = app.state::<PortalSessionLifecycle>();
        {
            let mut transition = lifecycle.begin_transition().await;
            let admission = transition.admit_start(Some(&admission_target()));
            assert_eq!(admission.portal_id(), Some("portal-1"));
        }

        let select_error = select_portal_capture_target(
            app.state::<SharedSession>(),
            app.state::<PortalSessionLifecycle>(),
        )
        .await
        .expect_err("the command must reject while an admission is live");
        assert!(select_error.contains("stop the active session"));
        let close_error = close_portal_capture_target(
            "portal-1".to_owned(),
            app.state::<SharedSession>(),
            app.state::<PortalSessionLifecycle>(),
        )
        .await
        .expect_err("the command must reject while an admission is live");
        assert!(close_error.contains("stop the active session"));
        assert_eq!(platform.select_calls.load(Ordering::SeqCst), 1);
        assert_eq!(platform.close_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn source_mutations_are_rejected_while_an_admission_outlives_the_session_slot() {
        let platform = Arc::new(FakePlatform::default());
        let lifecycle = lifecycle(platform.clone());
        let session = new_shared_session();

        // Exactly the provider-shutdown window: the shared session slot is
        // empty, but the start admission still owns the portal source.
        {
            let mut transition = lifecycle.begin_transition().await;
            let admission = transition.admit_start(Some(&admission_target()));
            assert_eq!(admission.portal_id(), Some("portal-1"));
        }
        assert!(session.try_lock().expect("session slot").is_none());

        let select_error = select_source(&session, &lifecycle)
            .await
            .expect_err("no picker while a session is admitted");
        assert!(select_error.contains("stop the active session"));
        let close_error = close_source("portal-1", &session, &lifecycle)
            .await
            .expect_err("no idle close while a session is admitted");
        assert!(close_error.contains("stop the active session"));
        assert_eq!(
            platform.select_calls.load(Ordering::SeqCst),
            0,
            "the command boundary must not open the picker after a start admission"
        );
        assert_eq!(platform.close_calls.load(Ordering::SeqCst), 0);
    }
}
