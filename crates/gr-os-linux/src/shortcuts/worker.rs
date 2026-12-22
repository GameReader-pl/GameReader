//! Async worker that owns one GlobalShortcuts portal session at a time.
//!
//! A session can only bind shortcuts once, so re-registration closes the old
//! session (which also dismisses its dialog) and creates a fresh one. The
//! worker deliberately survives a failed session: a retry command or a settings
//! change starts a new registration on the same thread.

use std::sync::Arc;
use std::time::Duration;

use ashpd::desktop::global_shortcuts::{
    Activated, Deactivated, GlobalShortcuts, Shortcut, ShortcutsChanged,
};
use ashpd::desktop::{ResponseError, Session};
use futures_util::{FutureExt, Stream, StreamExt};
use gr_core::{ShortcutAction, ShortcutBindingState, ShortcutStatus, ShortcutsSettings};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use super::activation::ActivationGate;
use super::plan::RegistrationPlan;
use super::PortalCommand;

type Publisher = Arc<dyn Fn(ShortcutStatus) + Send + Sync>;
type Dispatcher = Arc<dyn Fn(ShortcutAction) + Send + Sync>;

/// Starts one registration task. Injectable so the supervisor's rebind and
/// teardown behavior can be tested without a D-Bus portal. The supervisor
/// passes the generation-fenced dispatcher/publisher for that attempt.
pub(crate) type RegistrationStart = Arc<
    dyn Fn(ShortcutsSettings, watch::Receiver<bool>, Dispatcher, Publisher) -> JoinHandle<()>
        + Send
        + Sync,
>;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const SUPERVISOR_STOP_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn run(
    rx: mpsc::UnboundedReceiver<PortalCommand>,
    initial: ShortcutsSettings,
    dispatch: Dispatcher,
    publish: Publisher,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let status = RegistrationPlan::new(&initial).failed(&format!(
                "could not start the portal shortcut runtime: {error}"
            ));
            publish(status);
            return;
        }
    };
    let start: RegistrationStart = Arc::new(|settings, cancel, dispatch, publish| {
        tokio::spawn(async move {
            register_and_listen(settings, cancel, dispatch, publish).await;
        })
    });
    let panic_publish = Arc::clone(&publish);
    let panic_settings = initial.clone();
    // A supervisor panic must still leave a terminal status behind. Without
    // this guard the frontend would keep showing `pending` while the command
    // channel is closed and no retry could ever produce a new status.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(supervise(rx, initial, dispatch, publish, start))
    }));
    if outcome.is_err() {
        panic_publish(
            RegistrationPlan::new(&panic_settings)
                .failed("the desktop portal shortcut supervisor stopped unexpectedly"),
        );
    }
}

async fn supervise(
    mut rx: mpsc::UnboundedReceiver<PortalCommand>,
    mut settings: ShortcutsSettings,
    dispatch: Dispatcher,
    publish: Publisher,
    start: RegistrationStart,
) {
    let fence = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut generation = 0_u64;
    loop {
        publish(
            RegistrationPlan::new(&settings)
                .pending("waiting for the desktop portal to register global shortcuts"),
        );
        fence.store(generation, std::sync::atomic::Ordering::SeqCst);
        let attempt_publish = fenced_publisher(&publish, &fence, generation);
        let attempt_dispatch = fenced_dispatcher(&dispatch, &fence, generation);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let mut task = start(
            settings.clone(),
            cancel_rx,
            attempt_dispatch,
            attempt_publish,
        );
        let wake = tokio::select! {
            command = rx.recv() => SupervisorWake::Command(command),
            result = &mut task => SupervisorWake::Joined(result),
        };
        match wake {
            SupervisorWake::Command(Some(PortalCommand::Reregister(next))) => {
                // Fence before cancellation so a task that wakes from a
                // portal event while stopping cannot publish or dispatch.
                fence.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                stop_task(cancel_tx, Some(task)).await;
                settings = next;
            }
            SupervisorWake::Command(Some(PortalCommand::Shutdown) | None) => {
                fence.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                stop_task(cancel_tx, Some(task)).await;
                return;
            }
            SupervisorWake::Joined(result) => {
                if result.is_err() {
                    publish(
                        RegistrationPlan::new(&settings)
                            .failed("the desktop portal shortcut worker stopped unexpectedly"),
                    );
                }
                // This JoinHandle has already completed (its status was
                // published by the task) and must never be handed to
                // `stop_task`: polling a completed Tokio JoinHandle a second
                // time panics the supervisor. That consumed-handle path is
                // exactly the VUX-45 retry defect.
                match rx.recv().await {
                    Some(PortalCommand::Reregister(next)) => settings = next,
                    Some(PortalCommand::Shutdown) => return,
                    None => {
                        publish(RegistrationPlan::new(&settings).failed(
                            "the desktop portal shortcut supervisor lost its command channel",
                        ));
                        return;
                    }
                }
            }
        }
        // Any task from this attempt is either joined or stopped before the
        // next loop iteration. Bumping the fence makes a late publish/dispatch
        // from an aborted task a no-op.
        generation = generation.wrapping_add(1);
    }
}

fn fenced_publisher(
    publish: &Publisher,
    fence: &Arc<std::sync::atomic::AtomicU64>,
    generation: u64,
) -> Publisher {
    let publish = Arc::clone(publish);
    let fence = Arc::clone(fence);
    Arc::new(move |status| {
        if fence.load(std::sync::atomic::Ordering::SeqCst) == generation {
            publish(status);
        } else {
            debug!("ignoring status from a superseded shortcut registration");
        }
    })
}

fn fenced_dispatcher(
    dispatch: &Dispatcher,
    fence: &Arc<std::sync::atomic::AtomicU64>,
    generation: u64,
) -> Dispatcher {
    let dispatch = Arc::clone(dispatch);
    let fence = Arc::clone(fence);
    Arc::new(move |action| {
        if fence.load(std::sync::atomic::Ordering::SeqCst) == generation {
            dispatch(action);
        } else {
            debug!(
                ?action,
                "ignoring dispatch from a superseded shortcut registration"
            );
        }
    })
}

enum SupervisorWake {
    Command(Option<PortalCommand>),
    Joined(Result<(), tokio::task::JoinError>),
}

async fn stop_task(cancel_tx: watch::Sender<bool>, task: Option<JoinHandle<()>>) {
    let _ = cancel_tx.send(true);
    let Some(mut task) = task else {
        return;
    };
    if tokio::time::timeout(SUPERVISOR_STOP_TIMEOUT, &mut task)
        .await
        .is_err()
    {
        warn!("portal shortcut worker did not stop in time; aborting it");
        task.abort();
    }
}

async fn register_and_listen(
    settings: ShortcutsSettings,
    mut cancel: watch::Receiver<bool>,
    dispatch: Dispatcher,
    publish: Publisher,
) {
    let plan = RegistrationPlan::new(&settings);
    publish(plan.pending("contacting the desktop portal"));

    let portal = match tokio::select! {
        _ = cancel.changed() => return,
        result = GlobalShortcuts::new() => result,
    } {
        Ok(portal) => portal,
        Err(error) => {
            publish(failure_status(&plan, &error));
            return;
        }
    };
    let session = match tokio::select! {
        _ = cancel.changed() => return,
        result = portal.create_session(Default::default()) => result,
    } {
        Ok(session) => session,
        Err(error) => {
            publish(failure_status(&plan, &error));
            return;
        }
    };
    let Some(session_handle) = session_handle(&session) else {
        close_session(&session).await;
        publish(plan.failed("could not identify the desktop portal shortcut session"));
        return;
    };

    // Subscribe before binding. `bind_shortcuts` completes only after the
    // portal's Response signal (i.e. after the user dismisses the approval
    // dialog), and a press/release/rebind/close that lands during that wait
    // must not be lost. The streams are filtered against `session_handle` in
    // the event loop, and buffered events are replayed in timestamp order so
    // a release cannot overtake its activation and leave the one-shot latch
    // stuck.
    let (activated, deactivated, changed, closed) = match tokio::select! {
        _ = cancel.changed() => {
            close_session(&session).await;
            return;
        }
        result = async {
            tokio::try_join!(
                portal.receive_activated(),
                portal.receive_deactivated(),
                portal.receive_shortcuts_changed(),
                session.receive_closed(),
            )
        } => result,
    } {
        Ok(streams) => streams,
        Err(error) => {
            close_session(&session).await;
            publish(failure_status(&plan, &error));
            return;
        }
    };

    // ashpd's request future only completes after the portal's Response
    // signal, i.e. after the user dismisses the approval dialog. Publish the
    // pending state before awaiting it; a settings change or shutdown closes
    // the portal session, which dismisses the dialog.
    publish(plan.pending("waiting for the desktop portal to approve the shortcuts"));
    let shortcuts = plan.new_shortcuts();
    let request = match tokio::select! {
        _ = cancel.changed() => {
            close_session(&session).await;
            return;
        }
        result = portal.bind_shortcuts(&session, &shortcuts, None, Default::default()) => result,
    } {
        Ok(request) => request,
        Err(error) => {
            close_session(&session).await;
            publish(failure_status(&plan, &error));
            return;
        }
    };

    let response = match request.response() {
        Ok(response) => response,
        Err(error) => {
            close_session(&session).await;
            publish(failure_status(&plan, &error));
            return;
        }
    };

    let rows = bound_rows(response.shortcuts());
    let status = plan.bound(&rows);
    let no_shortcuts = status
        .bindings
        .iter()
        .all(|binding| binding.state != ShortcutBindingState::Registered);
    publish(status);
    if no_shortcuts {
        close_session(&session).await;
        return;
    }

    info!("portal global shortcuts registered");
    let mut gate = ActivationGate::default();
    let mut events = futures_util::stream::select_all(vec![
        activated.map(PortalEvent::Activated).boxed(),
        deactivated.map(PortalEvent::Deactivated).boxed(),
        changed.map(PortalEvent::Changed).boxed(),
        closed.map(|_| PortalEvent::Closed).boxed(),
    ]);
    loop {
        let event = tokio::select! {
            _ = cancel.changed() => {
                close_session(&session).await;
                return;
            }
            event = events.next() => {
                let Some(event) = event else {
                    publish(plan.failed("the desktop portal stopped delivering shortcut events"));
                    return;
                };
                event
            }
        };
        // Drain everything already buffered (including events that arrived
        // while the bind dialog was open) and process that batch in timestamp
        // order. `select_all` polls the four streams in an unspecified order;
        // without this, a buffered release could be handled before its press
        // and leave `ActivationGate` latched for a one-shot action.
        let batch = drain_ready(&mut events, event);
        if !replay_batch(
            batch,
            &plan,
            &session_handle,
            &mut gate,
            &dispatch,
            &publish,
        ) {
            close_session(&session).await;
            return;
        }
    }
}

/// Adds every event the merged streams already have buffered to `first`.
///
/// This is what replays events that arrived while the bind/approval wait was
/// in progress; the caller sorts and applies the returned batch.
fn drain_ready<S>(events: &mut S, first: PortalEvent) -> Vec<PortalEvent>
where
    S: Stream<Item = PortalEvent> + Unpin,
{
    let mut batch = vec![first];
    while let Some(Some(event)) = events.next().now_or_never() {
        batch.push(event);
    }
    batch
}

/// Replays one drained batch in deterministic order. Returns `false` when the
/// session must stop (a `Closed` event or a terminal stream failure).
fn replay_batch(
    mut batch: Vec<PortalEvent>,
    plan: &RegistrationPlan,
    session_handle: &str,
    gate: &mut ActivationGate,
    dispatch: &Dispatcher,
    publish: &Publisher,
) -> bool {
    batch.sort_by_key(PortalEvent::order);
    batch
        .into_iter()
        .all(|event| handle_event(event, plan, session_handle, gate, dispatch, publish))
}

/// One event from the four portal streams, merged for ordered replay.
enum PortalEvent {
    Activated(Activated),
    Deactivated(Deactivated),
    Changed(ShortcutsChanged),
    Closed,
}

impl PortalEvent {
    /// Sort key: timestamp first, then a stable intra-millisecond ordering
    /// (press before release, changes/close after both).
    fn order(&self) -> (Duration, u8) {
        match self {
            Self::Activated(event) => (event.timestamp(), 0),
            Self::Deactivated(event) => (event.timestamp(), 1),
            Self::Changed(_) => (Duration::MAX, 2),
            Self::Closed => (Duration::MAX, 3),
        }
    }
}

/// Applies one portal event. Returns `false` when the session must stop.
fn handle_event(
    event: PortalEvent,
    plan: &RegistrationPlan,
    session_handle: &str,
    gate: &mut ActivationGate,
    dispatch: &Dispatcher,
    publish: &Publisher,
) -> bool {
    match event {
        PortalEvent::Activated(event) => {
            if !belongs_to_session(event.session_handle().as_str(), session_handle) {
                debug!(
                    session = %event.session_handle().as_str(),
                    shortcut_id = event.shortcut_id(),
                    "ignoring activation from a stale portal session"
                );
                return true;
            }
            let Some(action) = plan.action_for_id(event.shortcut_id()) else {
                debug!(
                    shortcut_id = event.shortcut_id(),
                    "ignoring activation for an unknown portal shortcut"
                );
                return true;
            };
            if gate.activate(action, action.fires_once_per_press(), event.timestamp()) {
                dispatch(action);
            }
            true
        }
        PortalEvent::Deactivated(event) => {
            if belongs_to_session(event.session_handle().as_str(), session_handle) {
                if let Some(action) = plan.action_for_id(event.shortcut_id()) {
                    gate.deactivate(action);
                }
            }
            true
        }
        PortalEvent::Changed(event) => {
            if belongs_to_session(event.session_handle().as_str(), session_handle) {
                let status = plan.changed(&bound_rows(event.shortcuts()));
                info!(
                    state = ?status.state,
                    "desktop portal changed shortcut bindings"
                );
                publish(status);
            }
            true
        }
        PortalEvent::Closed => {
            publish(plan.failed("the desktop portal closed the shortcut session"));
            false
        }
    }
}

fn belongs_to_session(event_session: &str, current_session: &str) -> bool {
    event_session == current_session
}

fn bound_rows(shortcuts: &[Shortcut]) -> Vec<(String, String)> {
    shortcuts
        .iter()
        .map(|shortcut| {
            (
                shortcut.id().to_owned(),
                shortcut.trigger_description().to_owned(),
            )
        })
        .collect()
}

fn failure_status(plan: &RegistrationPlan, error: &ashpd::Error) -> ShortcutStatus {
    match classify_portal_error(error) {
        PortalFailure::Unsupported(reason) => plan.unsupported(&reason),
        PortalFailure::Failed(reason) => plan.failed(&reason),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PortalFailure {
    Unsupported(String),
    Failed(String),
}

fn classify_portal_error(error: &ashpd::Error) -> PortalFailure {
    match error {
        ashpd::Error::PortalNotFound(_) => PortalFailure::Unsupported(
            "this desktop's portal does not implement GlobalShortcuts; GNOME 48+ or KDE Plasma 5.27+ is required for Wayland global shortcuts"
                .to_owned(),
        ),
        ashpd::Error::Response(ResponseError::Cancelled) => PortalFailure::Failed(
            "the shortcut request was cancelled in the desktop portal".to_owned(),
        ),
        other => PortalFailure::Failed(format!(
            "the desktop portal could not register global shortcuts: {other}"
        )),
    }
}

fn session_handle(session: &Session<GlobalShortcuts>) -> Option<String> {
    // ashpd keeps `Session::path` private but implements `Serialize` for the
    // session as its object path. Using that public representation keeps the
    // stale-session filter without a second D-Bus round-trip.
    serde_json::to_value(session)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
}

async fn close_session(session: &Session<GlobalShortcuts>) {
    match tokio::time::timeout(CLOSE_TIMEOUT, session.close()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => warn!(%error, "failed to close the portal shortcut session"),
        Err(_) => warn!("timed out closing the portal shortcut session"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{ShortcutAction, ShortcutBinding};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    fn settings(home: &str) -> ShortcutsSettings {
        ShortcutsSettings {
            bindings: vec![ShortcutBinding {
                action: ShortcutAction::ShowSession,
                accelerator: home.to_owned(),
            }],
        }
    }

    fn no_op_publisher() -> Publisher {
        Arc::new(|_status: ShortcutStatus| {})
    }

    fn no_op_dispatch() -> Dispatcher {
        Arc::new(|_action: ShortcutAction| {})
    }

    fn recording_publisher() -> (Publisher, Arc<std::sync::Mutex<Vec<ShortcutStatus>>>) {
        let statuses = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = Arc::clone(&statuses);
        (
            Arc::new(move |status| {
                captured.lock().expect("status log").push(status);
            }),
            statuses,
        )
    }

    fn failing_then_live_start(
        starts: Arc<AtomicUsize>,
        events: mpsc::UnboundedSender<&'static str>,
        publisher: Publisher,
        panic_first: bool,
    ) -> RegistrationStart {
        Arc::new(
            move |settings,
                  mut cancel,
                  _attempt_dispatch: Dispatcher,
                  _attempt_publish: Publisher| {
                let starts = Arc::clone(&starts);
                let events = events.clone();
                let publisher = Arc::clone(&publisher);
                tokio::spawn(async move {
                    let attempt = starts.fetch_add(1, Ordering::SeqCst);
                    let _ = events.send("start");
                    if attempt == 0 {
                        let _ = events.send("fail");
                        if !panic_first {
                            publisher(
                                RegistrationPlan::new(&settings)
                                    .failed("synthetic registration failure"),
                            );
                        } else {
                            panic!("synthetic registration panic");
                        }
                        return;
                    }
                    let _ = cancel.changed().await;
                    let _ = events.send("cancel");
                })
            },
        )
    }

    #[tokio::test]
    async fn completed_failure_can_be_followed_by_a_successful_retry() {
        let (publisher, statuses) = recording_publisher();
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let start = failing_then_live_start(
            Arc::clone(&starts),
            events_tx.clone(),
            Arc::clone(&publisher),
            false,
        );
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            publisher,
            start,
        ));

        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(events_rx.recv().await, Some("fail"));
        command_tx
            .send(PortalCommand::Reregister(settings("F8")))
            .unwrap();
        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(starts.load(Ordering::SeqCst), 2);
        assert!(
            statuses
                .lock()
                .expect("status log")
                .iter()
                .any(|status| status.state == gr_core::ShortcutRuntimeState::Failed),
            "the completed failure must be published, not left pending"
        );

        command_tx.send(PortalCommand::Shutdown).unwrap();
        assert_eq!(events_rx.recv().await, Some("cancel"));
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
    }

    #[tokio::test]
    async fn a_panicked_registration_task_can_be_retried() {
        let (publisher, statuses) = recording_publisher();
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let start = failing_then_live_start(
            Arc::clone(&starts),
            events_tx.clone(),
            Arc::clone(&publisher),
            true,
        );
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            publisher,
            start,
        ));

        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(events_rx.recv().await, Some("fail"));
        command_tx
            .send(PortalCommand::Reregister(settings("F8")))
            .unwrap();
        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(starts.load(Ordering::SeqCst), 2);
        assert!(statuses
            .lock()
            .expect("status log")
            .iter()
            .any(|status| status.state == gr_core::ShortcutRuntimeState::Failed));

        command_tx.send(PortalCommand::Shutdown).unwrap();
        assert_eq!(events_rx.recv().await, Some("cancel"));
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
    }

    #[tokio::test]
    async fn repeated_completed_failures_each_start_a_fresh_attempt() {
        let (publisher, _statuses) = recording_publisher();
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let start = {
            let starts = Arc::clone(&starts);
            let events_tx = events_tx.clone();
            Arc::new(
                move |_settings: ShortcutsSettings,
                      mut cancel: watch::Receiver<bool>,
                      _attempt_dispatch: Dispatcher,
                      _attempt_publish: Publisher| {
                    let starts = Arc::clone(&starts);
                    let events_tx = events_tx.clone();
                    tokio::spawn(async move {
                        let attempt = starts.fetch_add(1, Ordering::SeqCst);
                        let _ = events_tx.send("start");
                        if attempt < 3 {
                            let _ = events_tx.send("fail");
                            return;
                        }
                        let _ = cancel.changed().await;
                        let _ = events_tx.send("cancel");
                    })
                },
            ) as RegistrationStart
        };
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            publisher,
            start,
        ));

        for attempt in 0..4 {
            assert_eq!(events_rx.recv().await, Some("start"));
            if attempt < 3 {
                assert_eq!(events_rx.recv().await, Some("fail"));
                command_tx
                    .send(PortalCommand::Reregister(settings("F8")))
                    .unwrap();
            }
        }
        assert_eq!(starts.load(Ordering::SeqCst), 4);

        command_tx.send(PortalCommand::Shutdown).unwrap();
        assert_eq!(events_rx.recv().await, Some("cancel"));
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
    }

    #[tokio::test]
    async fn shutdown_after_a_failed_attempt_exits_without_stopping_the_consumed_task() {
        let (publisher, _statuses) = recording_publisher();
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let start = failing_then_live_start(
            Arc::clone(&starts),
            events_tx,
            Arc::clone(&publisher),
            false,
        );
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            publisher,
            start,
        ));

        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(events_rx.recv().await, Some("fail"));
        command_tx.send(PortalCommand::Shutdown).unwrap();
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_task_aborts_a_live_task_that_ignores_cancellation() {
        struct AbortSignal(Option<mpsc::UnboundedSender<&'static str>>);
        impl Drop for AbortSignal {
            fn drop(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send("aborted");
                }
            }
        }

        let (publisher, _statuses) = recording_publisher();
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let start: RegistrationStart = {
            let events_tx = events_tx.clone();
            Arc::new(
                move |_settings,
                      _cancel,
                      _attempt_dispatch: Dispatcher,
                      _attempt_publish: Publisher| {
                    let events_tx = events_tx.clone();
                    tokio::spawn(async move {
                        let _signal = AbortSignal(Some(events_tx.clone()));
                        let _ = events_tx.send("start");
                        std::future::pending::<()>().await;
                    })
                },
            )
        };
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            publisher,
            start,
        ));
        assert_eq!(events_rx.recv().await, Some("start"));

        command_tx.send(PortalCommand::Shutdown).unwrap();
        tokio::time::advance(SUPERVISOR_STOP_TIMEOUT + Duration::from_millis(1)).await;
        assert_eq!(events_rx.recv().await, Some("aborted"));
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
    }

    fn activated_json(session: &str, shortcut_id: &str, timestamp_ms: u64) -> serde_json::Value {
        serde_json::json!([session, shortcut_id, timestamp_ms, {}])
    }

    fn replay_fixture() -> (
        RegistrationPlan,
        String,
        Arc<std::sync::Mutex<Vec<ShortcutAction>>>,
        Publisher,
    ) {
        let plan = RegistrationPlan::new(&settings("Home"));
        let session = "/org/freedesktop/portal/desktop/session/1_42/u/1".to_owned();
        let dispatched = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (publish, _statuses) = recording_publisher();
        (plan, session, dispatched, publish)
    }

    #[test]
    fn a_release_buffered_before_its_press_is_replayed_in_timestamp_order() {
        let (plan, session, dispatched, publish) = replay_fixture();
        let press: Activated =
            serde_json::from_value(activated_json(&session, "show_session-0", 10))
                .expect("activated event");
        let release: Deactivated =
            serde_json::from_value(activated_json(&session, "show_session-0", 11))
                .expect("deactivated event");
        let mut gate = ActivationGate::default();
        let dispatch: Dispatcher = {
            let dispatched = Arc::clone(&dispatched);
            Arc::new(move |action| {
                dispatched.lock().expect("dispatch log").push(action);
            })
        };
        // Deliberately reversed input order, as `select_all` may deliver the
        // two already-buffered streams.
        let events = vec![
            PortalEvent::Deactivated(release),
            PortalEvent::Activated(press),
        ];
        assert!(replay_batch(
            events, &plan, &session, &mut gate, &dispatch, &publish,
        ));
        assert_eq!(
            *dispatched.lock().expect("dispatch log"),
            vec![ShortcutAction::ShowSession]
        );
        // The release was observed after the press, so the one-shot gate is
        // open again for the next press.
        assert!(gate.activate(ShortcutAction::ShowSession, true, Duration::from_millis(12)));
    }

    #[tokio::test]
    async fn events_buffered_during_bind_are_drained_and_replayed_in_order() {
        let (plan, session, dispatched, publish) = replay_fixture();
        let press: Activated =
            serde_json::from_value(activated_json(&session, "show_session-0", 10))
                .expect("activated event");
        let release: Deactivated =
            serde_json::from_value(activated_json(&session, "show_session-0", 11))
                .expect("deactivated event");
        let mut events = futures_util::stream::iter(vec![
            PortalEvent::Deactivated(release),
            PortalEvent::Activated(press),
        ]);
        let first = events.next().await.expect("first buffered event");
        let batch = drain_ready(&mut events, first);
        assert_eq!(batch.len(), 2);

        let mut gate = ActivationGate::default();
        let dispatch: Dispatcher = {
            let dispatched = Arc::clone(&dispatched);
            Arc::new(move |action| {
                dispatched.lock().expect("dispatch log").push(action);
            })
        };
        assert!(replay_batch(
            batch, &plan, &session, &mut gate, &dispatch, &publish,
        ));
        assert_eq!(
            *dispatched.lock().expect("dispatch log"),
            vec![ShortcutAction::ShowSession]
        );
        assert!(
            gate.activate(ShortcutAction::ShowSession, true, Duration::from_millis(12)),
            "the buffered release must have cleared the one-shot latch"
        );
    }

    #[test]
    fn events_from_a_stale_session_never_dispatch_or_unlatch_the_current_one() {
        let (plan, session, dispatched, publish) = replay_fixture();
        let stale = "/org/freedesktop/portal/desktop/session/1_42/u/0";
        let stale_press: Activated =
            serde_json::from_value(activated_json(stale, "show_session-0", 10))
                .expect("activated event");
        let stale_release: Deactivated =
            serde_json::from_value(activated_json(stale, "show_session-0", 11))
                .expect("deactivated event");
        let current_press: Activated =
            serde_json::from_value(activated_json(&session, "show_session-0", 12))
                .expect("activated event");
        let mut gate = ActivationGate::default();
        let dispatch: Dispatcher = {
            let dispatched = Arc::clone(&dispatched);
            Arc::new(move |action| {
                dispatched.lock().expect("dispatch log").push(action);
            })
        };
        assert!(replay_batch(
            vec![
                PortalEvent::Deactivated(stale_release),
                PortalEvent::Activated(stale_press),
                PortalEvent::Activated(current_press),
            ],
            &plan,
            &session,
            &mut gate,
            &dispatch,
            &publish,
        ));
        assert_eq!(
            *dispatched.lock().expect("dispatch log"),
            vec![ShortcutAction::ShowSession]
        );
    }

    #[test]
    fn a_superseded_attempt_cannot_publish_status_or_dispatch() {
        let (statuses, captured) = recording_publisher();
        let fenced = fenced_publisher(&statuses, &Arc::new(AtomicU64::new(2)), 1);
        fenced(RegistrationPlan::new(&settings("Home")).failed("stale attempt"));
        assert!(
            captured.lock().expect("status log").is_empty(),
            "an old attempt must not overwrite the current status"
        );

        let dispatched = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&dispatched);
        let dispatch: Dispatcher = Arc::new(move |_action| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let fenced = fenced_dispatcher(&dispatch, &Arc::new(AtomicU64::new(2)), 1);
        fenced(ShortcutAction::ShowSession);
        assert_eq!(dispatched.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn portal_not_found_is_unsupported_not_a_generic_failure() {
        let error = ashpd::Error::PortalNotFound(
            ashpd::zbus::names::OwnedInterfaceName::try_from(
                "org.freedesktop.portal.GlobalShortcuts",
            )
            .expect("valid interface name"),
        );
        match classify_portal_error(&error) {
            PortalFailure::Unsupported(reason) => assert!(reason.contains("GlobalShortcuts")),
            other => panic!("expected unsupported, got {other:?}"),
        }
    }

    #[test]
    fn only_the_current_portal_session_may_dispatch() {
        assert!(belongs_to_session(
            "/org/freedesktop/portal/desktop/session/1_42/u/1",
            "/org/freedesktop/portal/desktop/session/1_42/u/1",
        ));
        assert!(!belongs_to_session(
            "/org/freedesktop/portal/desktop/session/1_42/u/0",
            "/org/freedesktop/portal/desktop/session/1_42/u/1",
        ));
    }

    #[test]
    fn a_cancelled_bind_request_is_reported_as_rejection() {
        match classify_portal_error(&ashpd::Error::Response(ResponseError::Cancelled)) {
            PortalFailure::Failed(reason) => assert!(reason.contains("cancelled")),
            other => panic!("expected failed, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn re_registration_cancels_the_old_session_and_starts_a_new_one() {
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let start: RegistrationStart = {
            let events_tx = events_tx.clone();
            let starts = Arc::clone(&starts);
            Arc::new(
                move |_settings,
                      mut cancel,
                      _attempt_dispatch: Dispatcher,
                      _attempt_publish: Publisher| {
                    let events_tx = events_tx.clone();
                    let starts = Arc::clone(&starts);
                    tokio::spawn(async move {
                        starts.fetch_add(1, Ordering::SeqCst);
                        let _ = events_tx.send("start");
                        let _ = cancel.changed().await;
                        let _ = events_tx.send("cancel");
                    })
                },
            )
        };
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let worker = tokio::spawn(supervise(
            command_rx,
            settings("Home"),
            no_op_dispatch(),
            no_op_publisher(),
            start,
        ));

        assert_eq!(events_rx.recv().await, Some("start"));
        command_tx
            .send(PortalCommand::Reregister(settings("F8")))
            .unwrap();
        assert_eq!(events_rx.recv().await, Some("cancel"));
        assert_eq!(events_rx.recv().await, Some("start"));
        assert_eq!(starts.load(Ordering::SeqCst), 2);

        command_tx.send(PortalCommand::Shutdown).unwrap();
        assert_eq!(events_rx.recv().await, Some("cancel"));
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("supervisor exits")
            .expect("supervisor task");
    }
}
