//! XDG desktop-portal GlobalShortcuts backend for Wayland sessions.
//!
//! The portal owns the key grabs and shows its own approval/configuration
//! dialog. This module owns one long-lived worker thread; each registration
//! attempt creates a fresh portal session (the interface only allows one
//! `BindShortcuts` call per session), publishes a truthful [`ShortcutStatus`],
//! and dispatches through the same [`ShortcutAction`] enum as the native
//! backend.

mod accelerator;
mod activation;
mod plan;
mod worker;

use std::fmt;
use std::sync::Arc;

use gr_core::{ShortcutAction, ShortcutStatus, ShortcutsSettings};
use parking_lot::Mutex;
use tokio::sync::mpsc::{self, UnboundedSender};
use tracing::warn;

/// Commands accepted by the portal worker.
#[derive(Debug)]
pub(crate) enum PortalCommand {
    /// Close the current portal session and register a new binding list.
    Reregister(ShortcutsSettings),
    /// Close the current portal session and stop the worker.
    Shutdown,
}

/// Handle to the dedicated portal-shortcut worker.
///
/// Dropping it asks the worker to close its portal session. The thread is not
/// joined: a portal dialog can be open, and blocking application shutdown on a
/// user response is worse than letting the session close asynchronously.
///
/// The handle can respawn the worker if its command channel is closed. That is
/// what makes `retry_shortcut_registration` recover from a panicked supervisor
/// instead of leaving the frontend stuck on `pending` forever.
pub struct PortalShortcuts {
    commands: Mutex<Option<UnboundedSender<PortalCommand>>>,
    dispatch: Arc<dyn Fn(ShortcutAction) + Send + Sync>,
    publish: Arc<dyn Fn(ShortcutStatus) + Send + Sync>,
}

impl fmt::Debug for PortalShortcuts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortalShortcuts")
            .field(
                "running",
                &self
                    .commands
                    .lock()
                    .as_ref()
                    .is_some_and(|sender| !sender.is_closed()),
            )
            .finish_non_exhaustive()
    }
}

impl PortalShortcuts {
    /// Spawns the worker and starts the initial registration.
    ///
    /// Async failures (portal missing, user rejection, disconnect) are
    /// reported through `publish`, never returned here. The returned error is
    /// only a thread-spawn failure.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error when the dedicated thread cannot start.
    pub fn start(
        settings: ShortcutsSettings,
        dispatch: Arc<dyn Fn(ShortcutAction) + Send + Sync>,
        publish: Arc<dyn Fn(ShortcutStatus) + Send + Sync>,
    ) -> Result<Self, String> {
        let service = Self {
            commands: Mutex::new(None),
            dispatch,
            publish,
        };
        let commands = spawn_worker(
            settings,
            Arc::clone(&service.dispatch),
            Arc::clone(&service.publish),
        )?;
        *service.commands.lock() = Some(commands);
        Ok(service)
    }

    /// Replaces the persisted bindings and re-registers.
    ///
    /// If the previous worker channel is closed (the supervisor panicked or
    /// exited unexpectedly), this restarts the worker with the latest settings
    /// and reports success. A spawn failure is returned so the caller can
    /// publish a failed status instead of leaving a stale `pending` state.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error when a replacement worker thread cannot be
    /// started.
    pub fn reregister(&self, settings: ShortcutsSettings) -> Result<(), String> {
        let mut commands = self.commands.lock();
        if let Some(sender) = commands.as_ref() {
            if sender
                .send(PortalCommand::Reregister(settings.clone()))
                .is_ok()
            {
                return Ok(());
            }
            warn!("portal shortcut worker is no longer running; restarting it");
        }
        let replacement = spawn_worker(
            settings,
            Arc::clone(&self.dispatch),
            Arc::clone(&self.publish),
        )?;
        *commands = Some(replacement);
        Ok(())
    }
}

fn spawn_worker(
    settings: ShortcutsSettings,
    dispatch: Arc<dyn Fn(ShortcutAction) + Send + Sync>,
    publish: Arc<dyn Fn(ShortcutStatus) + Send + Sync>,
) -> Result<UnboundedSender<PortalCommand>, String> {
    let (commands, receiver) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("portal-global-shortcuts".to_owned())
        .spawn(move || worker::run(receiver, settings, dispatch, publish))
        .map_err(|error| format!("could not start the portal shortcut thread: {error}"))?;
    Ok(commands)
}

impl Drop for PortalShortcuts {
    fn drop(&mut self) {
        if let Some(sender) = self.commands.lock().take() {
            let _ = sender.send(PortalCommand::Shutdown);
        }
    }
}
