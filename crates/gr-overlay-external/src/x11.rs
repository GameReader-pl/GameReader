//! Minimal X11 window control for the Linux overlay.
//!
//! winit can create an override-redirect window, which keeps the window
//! manager from focusing it or decorating it. It does not expose a re-raise,
//! and the game may map/raise its own window after the overlay is shown. A
//! second X11 connection can re-raise the overlay without borrowing winit's
//! connection or focus.

use std::sync::atomic::{AtomicBool, Ordering};

use tracing::warn;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt, StackMode};
use x11rb::rust_connection::RustConnection;

pub(crate) struct X11Overlay {
    connection: RustConnection,
    window: u32,
    raise_failed: AtomicBool,
}

impl X11Overlay {
    pub(crate) fn new(window: &Window) -> Option<Self> {
        let handle = window.window_handle().ok()?;
        let window_id = match handle.as_raw() {
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => return None,
        };
        let (connection, _) = x11rb::connect(None).ok()?;
        Some(Self {
            connection,
            window: window_id,
            raise_failed: AtomicBool::new(false),
        })
    }

    /// Moves the override-redirect window back to the top of the stack.
    ///
    /// There is no managed-window `_NET_WM_STATE_ABOVE` here: the WM ignores
    /// it for override-redirect windows, so this is the mechanism that keeps
    /// the overlay above a game that creates or raises a window mid-session.
    pub(crate) fn raise(&self) {
        let result = self
            .connection
            .configure_window(
                self.window,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            )
            .and_then(|_| self.connection.flush());
        if let Err(error) = result {
            if !self.raise_failed.swap(true, Ordering::Relaxed) {
                warn!(%error, "failed to raise the X11 overlay; it may sit under the game");
            }
        }
    }
}
