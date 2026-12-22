use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use tokio::sync::{oneshot, Notify};

use super::*;

#[derive(Default)]
struct FakePlatform {
    log: StdMutex<Vec<String>>,
    select_calls: AtomicUsize,
    close_calls: AtomicUsize,
    release_calls: AtomicUsize,
    select_result: StdMutex<Option<CaptureTarget>>,
    select_gate: StdMutex<Option<Arc<Gate>>>,
    close_gate: StdMutex<Option<Arc<Gate>>>,
    release_failure: StdMutex<Option<String>>,
}

#[derive(Default)]
struct Gate {
    entered: Notify,
    proceed: Notify,
}

impl FakePlatform {
    fn log(&self) -> Vec<String> {
        self.log.lock().expect("platform log").clone()
    }

    fn push_log(&self, entry: impl Into<String>) {
        self.log.lock().expect("platform log").push(entry.into());
    }

    fn select_calls(&self) -> usize {
        self.select_calls.load(Ordering::SeqCst)
    }

    fn close_calls(&self) -> usize {
        self.close_calls.load(Ordering::SeqCst)
    }

    fn release_calls(&self) -> usize {
        self.release_calls.load(Ordering::SeqCst)
    }

    fn set_select_gate(&self, gate: Arc<Gate>) {
        *self.select_gate.lock().expect("select gate") = Some(gate);
    }

    fn set_close_gate(&self, gate: Arc<Gate>) {
        *self.close_gate.lock().expect("close gate") = Some(gate);
    }

    fn fail_next_release(&self, error: &str) {
        *self.release_failure.lock().expect("release failure") = Some(error.to_owned());
    }
}

impl PortalPlatform for FakePlatform {
    fn select(&self) -> SelectFuture<'_> {
        Box::pin(async move {
            self.select_calls.fetch_add(1, Ordering::SeqCst);
            self.push_log("select");
            let gate = self.select_gate.lock().expect("select gate").clone();
            if let Some(gate) = gate {
                gate.entered.notify_one();
                gate.proceed.notified().await;
            }
            let result = self
                .select_result
                .lock()
                .expect("select result")
                .clone()
                .unwrap_or_else(|| portal("selected"));
            Ok(result)
        })
    }

    fn close_idle<'a>(&'a self, id: &'a str) -> CloseFuture<'a> {
        Box::pin(async move {
            self.close_calls.fetch_add(1, Ordering::SeqCst);
            self.push_log(format!("close:{id}"));
            let gate = self.close_gate.lock().expect("close gate").clone();
            if let Some(gate) = gate {
                gate.entered.notify_one();
                gate.proceed.notified().await;
            }
            Ok(())
        })
    }

    fn release<'a>(&'a self, id: &'a str) -> ReleaseFuture<'a> {
        Box::pin(async move {
            self.release_calls.fetch_add(1, Ordering::SeqCst);
            self.push_log(format!("release:{id}"));
            if let Some(error) = self.release_failure.lock().expect("release failure").take() {
                return Err(error);
            }
            Ok(true)
        })
    }
}

#[derive(Default)]
struct FakeSink {
    events: StdMutex<Vec<(String, Option<String>, &'static str)>>,
}

impl FakeSink {
    fn events(&self) -> Vec<(String, Option<String>, &'static str)> {
        self.events.lock().expect("release events").clone()
    }
}

impl PortalReleaseSink for FakeSink {
    fn released(&self, release: &PortalRelease, reason: &'static str) {
        self.events.lock().expect("release events").push((
            release.id.clone(),
            release.error.clone(),
            reason,
        ));
    }
}

fn lifecycle() -> (Arc<FakePlatform>, Arc<FakeSink>, PortalSessionLifecycle) {
    let platform = Arc::new(FakePlatform::default());
    let sink = Arc::new(FakeSink::default());
    let lifecycle = PortalSessionLifecycle::with_parts(platform.clone(), sink.clone());
    (platform, sink, lifecycle)
}

fn portal(id: &str) -> CaptureTarget {
    CaptureTarget::Portal {
        id: id.to_owned(),
        name: "Monitor".to_owned(),
    }
}

fn portal_id(target: &CaptureTarget) -> &str {
    match target {
        CaptureTarget::Portal { id, .. } => id,
        other => panic!("expected a portal target, got {other:?}"),
    }
}

fn position(log: &[String], entry: &str) -> usize {
    log.iter()
        .position(|line| line == entry)
        .unwrap_or_else(|| panic!("missing {entry:?} in {log:?}"))
}

async fn wait_for<T>(rx: &mut oneshot::Receiver<T>) -> T {
    tokio::time::timeout(Duration::from_secs(2), rx)
        .await
        .expect("test channel timed out")
        .expect("test channel closed")
}

#[tokio::test]
async fn only_portal_targets_take_native_ownership() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;
    let direct = transition.admit_start(None);
    assert_eq!(direct.portal_id(), None);
    let primary = transition.admit_start(Some(&CaptureTarget::Primary));
    assert_eq!(primary.portal_id(), None);
    assert!(transition.session_is_active());
    let released = transition
        .stop_provider_and_release(primary, async {}, "session stopped")
        .await;
    assert_eq!(released, None);
    assert!(!transition.session_is_active());
    assert_eq!(platform.release_calls(), 0);
    assert!(sink.events().is_empty());
}

#[tokio::test]
async fn accepted_start_releases_exactly_the_consumed_handle() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;
    let admission = transition.admit_start(Some(&portal("portal-1")));
    assert_eq!(admission.portal_id(), Some("portal-1"));

    let released = transition
        .stop_provider_and_release(admission.clone(), async {}, "session stopped")
        .await
        .expect("current lease releases");
    assert_eq!(released.id, "portal-1");
    assert!(released.closed);
    assert_eq!(released.error, None);
    assert_eq!(platform.log(), ["release:portal-1"]);
    assert_eq!(
        sink.events(),
        [("portal-1".to_owned(), None, "session stopped")]
    );

    assert_eq!(
        transition.abort_start(admission, "session stopped").await,
        None,
        "a released lease cannot close the next session's handle"
    );
    assert_eq!(platform.release_calls(), 1);
    assert_eq!(sink.events().len(), 1);
}

#[tokio::test]
async fn stale_stop_cannot_close_a_newer_consumed_session() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;
    let first = transition.admit_start(Some(&portal("portal-1")));
    let second = transition.admit_start(Some(&portal("portal-1")));

    assert_eq!(
        transition
            .stop_provider_and_release(first, async {}, "session stopped")
            .await,
        None
    );
    assert!(
        platform.release_calls() == 0,
        "the old stop must leave the newer session's stream alive"
    );
    assert!(
        transition.session_is_active(),
        "the stale stop must not clear the newer session's admission"
    );
    assert!(sink.events().is_empty());

    let released = transition
        .stop_provider_and_release(second, async {}, "session stopped")
        .await
        .expect("newest lease releases");
    assert_eq!(released.id, "portal-1");
    assert_eq!(platform.log(), ["release:portal-1"]);
}

#[tokio::test]
async fn a_replaced_handle_is_not_reported_as_a_cleanup_failure() {
    struct SupersededPlatform;

    impl PortalPlatform for SupersededPlatform {
        fn select(&self) -> SelectFuture<'_> {
            Box::pin(async { Ok(portal("portal-2")) })
        }

        fn close_idle<'a>(&'a self, _id: &'a str) -> CloseFuture<'a> {
            Box::pin(async { Ok(()) })
        }

        fn release<'a>(&'a self, _id: &'a str) -> ReleaseFuture<'a> {
            Box::pin(async { Ok(false) })
        }
    }

    let lifecycle = PortalSessionLifecycle::with_parts(
        Arc::new(SupersededPlatform),
        Arc::new(FakeSink::default()),
    );
    let mut transition = lifecycle.begin_transition().await;
    let admission = transition.admit_start(Some(&portal("portal-1")));
    let released = transition
        .abort_start(admission, "session start failed")
        .await
        .expect("the current lease still releases");
    assert!(!released.closed);
    assert_eq!(
        released.error, None,
        "a newer selection already closing the old handle is not a failure"
    );
}

#[tokio::test]
async fn failed_start_rollback_releases_exactly_once_and_emits_terminal_event() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;
    let admission = transition.admit_start(Some(&portal("portal-1")));

    let released = transition
        .abort_start(admission, "session start failed")
        .await
        .expect("rollback owns the lease");
    assert_eq!(released.id, "portal-1");
    assert_eq!(platform.log(), ["release:portal-1"]);
    assert_eq!(
        sink.events(),
        [("portal-1".to_owned(), None, "session start failed")],
        "the webview must receive exactly one terminal event for the consumed handle"
    );
    assert!(
        !transition.session_is_active(),
        "the failed start must reopen idle source selection"
    );
    drop(transition);

    // A retry after the rollback finds no session and may open the picker.
    let selected = lifecycle
        .select_idle_source(|| async { false })
        .await
        .expect("idle picker after rollback");
    assert!(matches!(selected, CaptureTarget::Portal { .. }));
    assert_eq!(platform.select_calls(), 1);
}

#[tokio::test]
async fn production_start_helper_rolls_back_a_failed_preparation() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;

    let error = transition
        .run_admitted_start(
            Some(&portal("portal-1")),
            || async { Err::<(), _>("provider preparation failed".to_owned()) },
            "session start failed",
        )
        .await
        .expect_err("preparation fails");
    assert_eq!(error, "provider preparation failed");
    assert_eq!(platform.log(), ["release:portal-1"]);
    assert_eq!(
        sink.events(),
        [("portal-1".to_owned(), None, "session start failed")]
    );
    assert!(
        !transition.session_is_active(),
        "the failed start helper must clear the admission"
    );
}

#[tokio::test]
async fn production_start_helper_keeps_ownership_after_success() {
    let (platform, sink, lifecycle) = lifecycle();
    let mut transition = lifecycle.begin_transition().await;

    let (value, admission) = transition
        .run_admitted_start(
            Some(&portal("portal-1")),
            || async { Ok::<_, String>(42) },
            "session start failed",
        )
        .await
        .expect("preparation succeeds");
    assert_eq!(value, 42);
    assert_eq!(admission.portal_id(), Some("portal-1"));
    assert!(transition.session_is_active());
    assert_eq!(platform.release_calls(), 0);
    assert!(sink.events().is_empty());
}

#[tokio::test]
async fn failed_start_rollback_reports_cleanup_failure_and_drops_ownership() {
    let (platform, sink, lifecycle) = lifecycle();
    platform.fail_next_release("timed out closing the portal ScreenCast session");
    let mut transition = lifecycle.begin_transition().await;
    let admission = transition.admit_start(Some(&portal("portal-1")));

    let released = transition
        .abort_start(admission.clone(), "session start failed")
        .await
        .expect("rollback still owns the lease");
    assert!(!released.closed);
    assert_eq!(
        released.error.as_deref(),
        Some("timed out closing the portal ScreenCast session")
    );
    assert_eq!(
        sink.events(),
        [(
            "portal-1".to_owned(),
            Some("timed out closing the portal ScreenCast session".to_owned()),
            "session start failed"
        )],
        "the terminal event must still invalidate the consumed handle"
    );
    assert_eq!(
        transition
            .abort_start(admission, "session start failed")
            .await,
        None,
        "ownership is cleared even when the compositor close fails"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn picker_and_idle_close_wait_for_provider_stop_before_release() {
    let (platform, sink, lifecycle) = lifecycle();
    let lifecycle = Arc::new(lifecycle);
    let admission = {
        let mut transition = lifecycle.begin_transition().await;
        let admission = transition.admit_start(Some(&portal("portal-1")));
        // Accepted start: the session is installed and the transition ends.
        drop(transition);
        admission
    };

    let (stop_entered_tx, mut stop_entered_rx) = oneshot::channel();
    let (finish_stop_tx, finish_stop_rx) = oneshot::channel();
    let stop_lifecycle = Arc::clone(&lifecycle);
    let stop_platform = Arc::clone(&platform);
    let stop = tokio::spawn(async move {
        let mut transition = stop_lifecycle.begin_transition().await;
        transition
            .stop_provider_and_release(
                admission,
                async move {
                    let _ = stop_entered_tx.send(());
                    let _ = finish_stop_rx.await;
                    stop_platform.push_log("provider-stop-done");
                },
                "session stopped",
            )
            .await
    });
    wait_for(&mut stop_entered_rx).await;

    let picker_lifecycle = Arc::clone(&lifecycle);
    let picker = tokio::spawn(async move {
        picker_lifecycle
            .select_idle_source(|| async { false })
            .await
    });
    let closer_lifecycle = Arc::clone(&lifecycle);
    let closer = tokio::spawn(async move {
        closer_lifecycle
            .close_idle_source("portal-1", || async { false })
            .await
    });

    tokio::task::yield_now().await;
    assert_eq!(
        platform.release_calls(),
        0,
        "no source may be closed while the provider is still shutting down"
    );
    assert_eq!(platform.select_calls(), 0, "the picker must stay queued");
    assert_eq!(platform.close_calls(), 0, "idle close must stay queued");

    finish_stop_tx.send(()).expect("finish provider stop");
    let released = stop.await.expect("stop task").expect("owned lease");
    assert_eq!(released.id, "portal-1");

    picker
        .await
        .expect("picker task")
        .expect("picker runs idle");
    closer.await.expect("close task").expect("idle close runs");

    let log = platform.log();
    let provider_done = position(&log, "provider-stop-done");
    let release = position(&log, "release:portal-1");
    assert!(
        provider_done < release,
        "provider shutdown must finish before the exact handle is released: {log:?}"
    );
    assert!(
        release < position(&log, "select"),
        "the queued picker may only run after teardown released the handle: {log:?}"
    );
    assert!(
        release < position(&log, "close:portal-1"),
        "the queued idle close may only run after teardown released the handle: {log:?}"
    );
    assert_eq!(
        sink.events(),
        [("portal-1".to_owned(), None, "session stopped")]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_selection_cannot_replace_an_accepted_start() {
    let (platform, _sink, lifecycle) = lifecycle();
    let lifecycle = Arc::new(lifecycle);

    let mut start = lifecycle.begin_transition().await;
    let _admission = start.admit_start(Some(&portal("portal-1")));

    let picker_lifecycle = Arc::clone(&lifecycle);
    let picker = tokio::spawn(async move {
        picker_lifecycle
            .select_idle_source(|| async { false })
            .await
    });
    let closer_lifecycle = Arc::clone(&lifecycle);
    let closer = tokio::spawn(async move {
        closer_lifecycle
            .close_idle_source("portal-1", || async { false })
            .await
    });

    tokio::task::yield_now().await;
    assert_eq!(
        platform.select_calls(),
        0,
        "a selection queued behind an accepted start must not open the picker"
    );
    assert_eq!(platform.close_calls(), 0);

    // The accepted start completes and installs the live session.
    drop(start);

    let picker_error = picker
        .await
        .expect("picker task")
        .expect_err("an active session rejects the picker");
    assert!(picker_error.contains("stop the active session"));
    let close_error = closer
        .await
        .expect("close task")
        .expect_err("an active session rejects idle close");
    assert!(close_error.contains("stop the active session"));
    assert_eq!(
        platform.select_calls(),
        0,
        "no picker may replace the accepted active capture"
    );
    assert_eq!(platform.close_calls(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_picker_holds_the_transition_across_the_platform_operation() {
    let (platform, _sink, lifecycle) = lifecycle();
    let lifecycle = Arc::new(lifecycle);
    let gate = Arc::new(Gate::default());
    platform.set_select_gate(Arc::clone(&gate));
    *platform.select_result.lock().expect("select result") = Some(portal("portal-2"));

    let picker_lifecycle = Arc::clone(&lifecycle);
    let picker = tokio::spawn(async move {
        picker_lifecycle
            .select_idle_source(|| async { false })
            .await
    });
    gate.entered.notified().await;

    // A start arriving while the picker is open must wait for the user's
    // choice instead of adopting a target the picker could later replace.
    let (admitted_tx, mut admitted_rx) = oneshot::channel();
    let start_lifecycle = Arc::clone(&lifecycle);
    let start = tokio::spawn(async move {
        let mut transition = start_lifecycle.begin_transition().await;
        let admission = transition.admit_start(Some(&portal("portal-2")));
        let _ = admitted_tx.send(());
        drop(transition);
        admission
    });

    tokio::task::yield_now().await;
    assert!(
        admitted_rx.try_recv().is_err(),
        "start must not be admitted while the picker still owns the transition"
    );

    gate.proceed.notify_one();
    let selected = picker.await.expect("picker task").expect("picker succeeds");
    assert_eq!(portal_id(&selected), "portal-2");

    let admission = start.await.expect("start task");
    assert_eq!(admission.portal_id(), Some("portal-2"));
    assert_eq!(platform.select_calls(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_close_holds_the_transition_across_the_platform_operation() {
    let (platform, _sink, lifecycle) = lifecycle();
    let lifecycle = Arc::new(lifecycle);
    let gate = Arc::new(Gate::default());
    platform.set_close_gate(Arc::clone(&gate));

    let closer_lifecycle = Arc::clone(&lifecycle);
    let closer = tokio::spawn(async move {
        closer_lifecycle
            .close_idle_source("portal-1", || async { false })
            .await
    });
    gate.entered.notified().await;

    let (admitted_tx, mut admitted_rx) = oneshot::channel();
    let start_lifecycle = Arc::clone(&lifecycle);
    let start = tokio::spawn(async move {
        let mut transition = start_lifecycle.begin_transition().await;
        let admission = transition.admit_start(Some(&portal("portal-2")));
        let _ = admitted_tx.send(());
        drop(transition);
        admission
    });

    tokio::task::yield_now().await;
    assert!(
        admitted_rx.try_recv().is_err(),
        "start must not be admitted while the idle close still owns the transition"
    );

    gate.proceed.notify_one();
    closer
        .await
        .expect("close task")
        .expect("idle close succeeds");
    let admission = start.await.expect("start task");
    assert_eq!(admission.portal_id(), Some("portal-2"));
    assert_eq!(platform.close_calls(), 1);
}
