use std::time::Duration;

use gr_core::CaptureTarget;
use gr_os::ForegroundScope;
use parking_lot::Mutex;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Manager};
use tokio::time::MissedTickBehavior;

use super::native;

/// How often the foreground window is checked during a session. Faster than a
/// player can switch windows and reach for a key.
const FOREGROUND_POLL: Duration = Duration::from_millis(100);

/// The running session's foreground watcher, if it needs one.
#[derive(Debug, Default)]
pub struct SessionScopeWatch(Mutex<Option<JoinHandle<()>>>);

/// Lets the native shortcuts take their keys while this session's game or
/// GameReader is in the foreground.
pub(crate) fn session_started(app: &AppHandle, target: &CaptureTarget) {
    if !matches!(gr_os::shortcut_backend(), gr_os::ShortcutBackend::Native) {
        return;
    }
    let scope = ForegroundScope::for_target(target);
    tracing::debug!(?scope, "session shortcuts armed");
    if scope.is_anywhere() {
        native::set_in_scope(app, true);
        return;
    }
    let watched = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        let mut ticks = tokio::time::interval(FOREGROUND_POLL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut in_scope = false;
        loop {
            ticks.tick().await;
            let Some(covered) = scope.covers_foreground() else {
                continue;
            };
            if covered != in_scope {
                in_scope = covered;
                native::set_in_scope(&watched, covered);
            }
        }
    });
    if let Some(previous) = app.state::<SessionScopeWatch>().0.lock().replace(task) {
        previous.abort();
    }
}

/// Releases every native shortcut key. Safe to call without a session.
pub(crate) async fn session_stopped(app: &AppHandle) {
    let watcher = app.state::<SessionScopeWatch>().0.lock().take();
    if let Some(task) = watcher {
        task.abort();
        // An aborted task may still be finishing its current tick. Wait for it,
        // or that tick could take the keys again after the release below. The
        // result is only the cancellation.
        let _ = task.await;
    }
    if matches!(gr_os::shortcut_backend(), gr_os::ShortcutBackend::Native) {
        native::set_in_scope(app, false);
    }
}
