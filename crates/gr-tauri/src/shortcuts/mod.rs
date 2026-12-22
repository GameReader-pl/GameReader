//! Global shortcut registration and truthful runtime status.
//!
//! The native `tauri-plugin-global-shortcut` path stays in place for Windows,
//! macOS and Linux X11. Wayland sessions use the XDG GlobalShortcuts portal
//! through `gr-os`; every backend publishes the same [`gr_core::ShortcutStatus`]
//! so the frontend never has to inspect the session type itself.
//!
//! A native registration takes the key away from every other program, so it is
//! held only during a session and only while the captured game or GameReader is
//! in the foreground. The portal backend has no such scope: the desktop owns
//! its bindings, and replacing them can prompt the user.

mod dispatch;
mod hold;
mod native;
mod session_scope;
mod status;

use std::sync::Arc;

pub(crate) use dispatch::dispatch;
pub use native::NativeShortcuts;
pub use session_scope::SessionScopeWatch;
pub(crate) use session_scope::{session_started, session_stopped};
pub use status::{ShortcutStatusStore, ShortcutsStatusChanged};

use gr_core::{ShortcutBackend, ShortcutBindingState, ShortcutStatus, ShortcutsSettings};
use tauri::{AppHandle, Manager};

/// Applies the current settings to the session's selected backend.
///
/// The native backend checks that every accelerator can be registered, then
/// holds them only while a session is in scope (see [`session_started`]).
///
/// On the portal backend this starts the long-lived worker once and asks it to
/// register; later calls reuse the worker. Async portal failures are delivered
/// through the status store and the `shortcuts-status-changed` event.
pub fn register_all(
    app: &AppHandle,
    settings: &ShortcutsSettings,
    store: &Arc<ShortcutStatusStore>,
) {
    match gr_os::shortcut_backend() {
        gr_os::ShortcutBackend::Native => native::configure(app, settings, store),
        gr_os::ShortcutBackend::Portal => register_portal(app, settings, store),
        gr_os::ShortcutBackend::Unsupported(reason) => {
            store.set(ShortcutStatus::all(
                ShortcutBackend::Unsupported,
                settings,
                ShortcutBindingState::Unsupported,
                Some(reason.to_owned()),
            ));
        }
    }
}

/// Status to publish before the first registration attempt.
#[must_use]
pub fn initial_status(settings: &ShortcutsSettings) -> ShortcutStatus {
    match gr_os::shortcut_backend() {
        gr_os::ShortcutBackend::Native => {
            ShortcutStatus::pending(ShortcutBackend::Native, settings)
        }
        gr_os::ShortcutBackend::Portal => {
            ShortcutStatus::pending(ShortcutBackend::Portal, settings)
        }
        gr_os::ShortcutBackend::Unsupported(reason) => ShortcutStatus::all(
            ShortcutBackend::Unsupported,
            settings,
            ShortcutBindingState::Unsupported,
            Some(reason.to_owned()),
        ),
    }
}

/// Re-registers after a settings change or an explicit retry.
pub fn reregister(app: &AppHandle, settings: &ShortcutsSettings) {
    let Some(store) = app
        .try_state::<Arc<ShortcutStatusStore>>()
        .map(|state| Arc::clone(state.inner()))
    else {
        tracing::warn!("shortcut status store is unavailable; cannot re-register");
        return;
    };
    register_all(app, settings, &store);
}

fn register_portal(
    app: &AppHandle,
    settings: &ShortcutsSettings,
    store: &Arc<ShortcutStatusStore>,
) {
    store.set(ShortcutStatus::pending(ShortcutBackend::Portal, settings));
    if let Some(service) = app.try_state::<gr_os::PortalShortcuts>() {
        if let Err(error) = service.inner().reregister(settings.clone()) {
            tracing::warn!(%error, "failed to restart the portal shortcut worker");
            store.set(ShortcutStatus::all(
                ShortcutBackend::Portal,
                settings,
                ShortcutBindingState::Failed,
                Some(error),
            ));
        }
        return;
    }

    let dispatch: Arc<dyn Fn(gr_core::ShortcutAction) + Send + Sync> = {
        let app = app.clone();
        Arc::new(move |action| dispatch(app.clone(), action))
    };
    let publish: Arc<dyn Fn(ShortcutStatus) + Send + Sync> = {
        let store = Arc::clone(store);
        Arc::new(move |status| store.set(status))
    };
    match gr_os::PortalShortcuts::start(settings.clone(), dispatch, publish) {
        Ok(service) => {
            if !app.manage(service) {
                tracing::warn!("portal shortcut service was already managed");
            }
        }
        Err(error) => {
            tracing::warn!(%error, "failed to start portal shortcut backend");
            store.set(ShortcutStatus::all(
                ShortcutBackend::Portal,
                settings,
                ShortcutBindingState::Failed,
                Some(error),
            ));
        }
    }
}
