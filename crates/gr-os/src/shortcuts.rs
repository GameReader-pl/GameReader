//! Shortcut transport selection and the Wayland portal adapter facade.
//!
//! The composition root never reads `DISPLAY`/`WAYLAND_DISPLAY`. This module
//! picks the transport from the platform facade and exposes one opaque handle
//! for the portal backend.

use std::sync::Arc;

use gr_core::{ShortcutAction, ShortcutStatus, ShortcutsSettings};

/// Which registration path the composition root should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutBackend {
    /// The existing `tauri-plugin-global-shortcut` backend (Windows, macOS,
    /// Linux X11).
    Native,
    /// The XDG desktop-portal GlobalShortcuts backend.
    Portal,
    /// No transport can work in this session; the reason is user-facing.
    Unsupported(&'static str),
}

/// Selects the shortcut transport for the running session.
#[must_use]
pub fn shortcut_backend() -> ShortcutBackend {
    #[cfg(target_os = "linux")]
    {
        match gr_os_linux::shortcut_transport() {
            gr_os_linux::ShortcutTransport::Native => ShortcutBackend::Native,
            gr_os_linux::ShortcutTransport::Portal => ShortcutBackend::Portal,
            gr_os_linux::ShortcutTransport::Unsupported(reason) => {
                ShortcutBackend::Unsupported(reason)
            }
        }
    }
    #[cfg(all(not(target_os = "linux"), any(windows, target_os = "macos")))]
    {
        ShortcutBackend::Native
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        ShortcutBackend::Unsupported("global shortcuts are not implemented on this platform")
    }
}

/// Handle to the Linux portal-shortcut worker.
///
/// On non-Linux targets this type still exists so the composition root can be
/// target-independent, but [`Self::start`] returns an error and it is never
/// constructed.
#[derive(Debug)]
pub struct PortalShortcuts {
    #[cfg(target_os = "linux")]
    inner: gr_os_linux::PortalShortcuts,
}

impl PortalShortcuts {
    /// Starts the portal worker.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error when this target has no portal backend or
    /// its worker thread cannot start.
    pub fn start(
        settings: ShortcutsSettings,
        dispatch: Arc<dyn Fn(ShortcutAction) + Send + Sync>,
        publish: Arc<dyn Fn(ShortcutStatus) + Send + Sync>,
    ) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        {
            gr_os_linux::PortalShortcuts::start(settings, dispatch, publish)
                .map(|inner| Self { inner })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (settings, dispatch, publish);
            Err("portal global shortcuts are only available on Linux".to_owned())
        }
    }

    /// Replaces the persisted binding list and re-registers.
    ///
    /// Returns an error when a dead worker cannot be replaced, so the
    /// composition root can publish `failed` instead of leaving the previous
    /// `pending` status forever.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error when this target has no portal backend or a
    /// replacement worker thread cannot start.
    pub fn reregister(&self, settings: ShortcutsSettings) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            self.inner.reregister(settings)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = settings;
            Err("portal global shortcuts are only available on Linux".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_target_selects_one_transport() {
        assert!(matches!(
            shortcut_backend(),
            ShortcutBackend::Native | ShortcutBackend::Portal | ShortcutBackend::Unsupported(_)
        ));
    }
}
