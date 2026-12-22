use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

use gr_core::{ShortcutBinding, ShortcutsSettings};
use parking_lot::Mutex;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use super::dispatch::dispatch;
use super::hold::{KeyRegistrar, ShortcutHold};
use super::status::ShortcutStatusStore;

/// Native registration state. Only touched on the main thread, where the
/// plugin registers keys and receives their events: the plugin holds a lock
/// its event handler needs while it waits for the main thread, so calling it
/// from a worker could deadlock.
#[derive(Debug, Default)]
pub struct NativeShortcuts(Mutex<ShortcutHold>);

/// Applies the bindings and publishes which of them can be registered.
///
/// Returns after the status is published, so a command that rebinds a shortcut
/// can be followed by a status read.
pub(super) fn configure(
    app: &AppHandle,
    settings: &ShortcutsSettings,
    store: &Arc<ShortcutStatusStore>,
) {
    let (done, finished) = mpsc::channel();
    let task = {
        let app = app.clone();
        let settings = settings.clone();
        let store = Arc::clone(store);
        move || {
            let status = app
                .state::<NativeShortcuts>()
                .0
                .lock()
                .configure(&PluginKeys(&app), settings);
            store.set(status);
            let _ = done.send(());
        }
    };
    if let Err(error) = app.run_on_main_thread(task) {
        tracing::warn!(%error, "could not reach the main thread to register shortcuts");
        return;
    }
    // Fails only when the event loop drops the task because the app is closing.
    let _ = finished.recv();
}

/// Takes or releases the configured keys without waiting for the result.
/// Calls are applied in order.
pub(super) fn set_in_scope(app: &AppHandle, in_scope: bool) {
    let task = {
        let app = app.clone();
        move || {
            let status = app
                .state::<NativeShortcuts>()
                .0
                .lock()
                .set_in_scope(&PluginKeys(&app), in_scope);
            let Some(status) = status else {
                return;
            };
            let store = app.state::<Arc<ShortcutStatusStore>>();
            // Returning to the game is routine; only a changed result is news.
            if store.get() != status {
                store.set(status);
            }
        }
    };
    if let Err(error) = app.run_on_main_thread(task) {
        tracing::warn!(%error, in_scope, "could not reach the main thread to switch shortcuts");
    }
}

/// Registers keys through the native `global-hotkey` plugin.
struct PluginKeys<'app>(&'app AppHandle);

impl KeyRegistrar for PluginKeys<'_> {
    fn register(&self, binding: &ShortcutBinding) -> Result<(), String> {
        let action = binding.action;
        let accelerator = binding.accelerator.as_str();
        let once = action.fires_once_per_press();
        // A missed `Released` leaves a one-shot shortcut dead until the key is
        // registered again.
        let pressed = AtomicBool::new(false);
        self.0
            .global_shortcut()
            .on_shortcut(
                accelerator,
                move |app, _shortcut, event| match event.state {
                    ShortcutState::Released => pressed.store(false, Ordering::Relaxed),
                    ShortcutState::Pressed if !once || !pressed.swap(true, Ordering::Relaxed) => {
                        dispatch(app.clone(), action)
                    }
                    ShortcutState::Pressed => {}
                },
            )
            .map_err(|error| {
                tracing::warn!(%error, %accelerator, %action, "global shortcut registration failed");
                error.to_string()
            })
    }

    fn unregister(&self, binding: &ShortcutBinding) {
        let accelerator = binding.accelerator.as_str();
        if let Err(error) = self.0.global_shortcut().unregister(accelerator) {
            tracing::warn!(%error, %accelerator, "global shortcut unregister failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::ShortcutAction;
    use tauri_plugin_global_shortcut::Shortcut;

    #[test]
    fn default_skip_is_a_valid_noncolliding_global_shortcut() {
        let defaults = ShortcutsSettings::default();
        defaults.validate().unwrap();
        let parsed: Vec<Shortcut> = defaults
            .bindings
            .iter()
            .map(|binding| binding.accelerator.parse().unwrap())
            .collect();
        let skip: Shortcut = ShortcutAction::Skip.default_accelerator().parse().unwrap();
        assert_eq!(ShortcutAction::Skip.default_accelerator(), "End");
        assert_eq!(
            parsed.iter().filter(|shortcut| **shortcut == skip).count(),
            1
        );
    }
}
