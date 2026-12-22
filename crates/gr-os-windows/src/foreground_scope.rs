#![allow(unsafe_code)]
//! Which foreground windows belong to a session's capture target.
//!
//! A `RegisterHotKey` registration takes the key away from every other program,
//! so the session's shortcuts may only be held while the player is in the game
//! or in GameReader. This is the query behind that decision.

use gr_core::CaptureTarget;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::enumeration::process_id_for_window;
use crate::gpu_capture::geometry::{resolve_monitor, window_on_monitor};

/// Foreground windows in which a session's shortcuts should work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForegroundScope {
    /// The target cannot be tied to a window on this desktop: the game runs on
    /// another machine, or its process could not be resolved.
    Anywhere,
    /// Windows of the captured game's process, and GameReader itself.
    Process {
        /// Process that owns the captured window.
        pid: u32,
    },
    /// Windows on the captured display, and GameReader itself. `None` is the
    /// primary display.
    Monitor {
        /// Win32 monitor id, as in [`CaptureTarget::Monitor`].
        id: Option<u32>,
    },
}

impl ForegroundScope {
    /// Derives the scope from the session's capture target.
    ///
    /// A window whose process cannot be resolved falls back to
    /// [`Self::Anywhere`], so the shortcuts keep working in the game.
    #[must_use]
    pub fn for_target(target: &CaptureTarget) -> Self {
        match target {
            CaptureTarget::Primary => Self::Monitor { id: None },
            CaptureTarget::Monitor { id } => Self::Monitor { id: Some(*id) },
            CaptureTarget::Window { hwnd, title } => match process_id_for_window(*hwnd) {
                Some(pid) => Self::Process { pid },
                None => {
                    tracing::warn!(
                        title,
                        "could not resolve the game process; shortcuts stay active in every window"
                    );
                    Self::Anywhere
                }
            },
            CaptureTarget::Device { .. } | CaptureTarget::Portal { .. } => Self::Anywhere,
        }
    }

    /// Whether every foreground window is in scope, so there is nothing to watch.
    #[must_use]
    pub fn is_anywhere(&self) -> bool {
        matches!(self, Self::Anywhere)
    }

    /// Whether the current foreground window is in scope.
    ///
    /// `None` when Windows reports no foreground window, which happens briefly
    /// while activation moves between two windows.
    #[must_use]
    pub fn covers_foreground(&self) -> Option<bool> {
        if self.is_anywhere() {
            return Some(true);
        }
        // SAFETY: plain query; the returned handle is only used for further queries.
        let foreground = unsafe { GetForegroundWindow() }.0 as usize as u64;
        let pid = process_id_for_window(foreground)?;
        Some(self.covers(pid, std::process::id(), |id| on_monitor(foreground, id)))
    }

    fn covers(
        &self,
        foreground_pid: u32,
        own_pid: u32,
        on_monitor: impl FnOnce(Option<u32>) -> bool,
    ) -> bool {
        // Our own windows always count: the session monitor, and the overlay
        // while its ROI edit mode takes input.
        if foreground_pid == own_pid {
            return true;
        }
        match self {
            Self::Anywhere => true,
            Self::Process { pid } => foreground_pid == *pid,
            Self::Monitor { id } => on_monitor(*id),
        }
    }
}

/// Whether `hwnd` is on the display `id`. A display that can no longer be
/// queried counts as a match, so a layout change cannot disable the shortcuts.
fn on_monitor(hwnd: u64, id: Option<u32>) -> bool {
    let Ok(monitor) = resolve_monitor(id) else {
        return true;
    };
    window_on_monitor(hwnd).is_ok_and(|window| window.monitor.identity() == monitor.identity())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u32 = 1;
    const GAME: u32 = 2;
    const BROWSER: u32 = 3;

    #[test]
    fn a_captured_window_covers_its_process_and_gamereader_only() {
        let scope = ForegroundScope::Process { pid: GAME };
        let unused = |_| unreachable!("a window target never looks at monitors");
        assert!(scope.covers(GAME, OWN, unused));
        assert!(scope.covers(OWN, OWN, unused));
        assert!(!scope.covers(BROWSER, OWN, unused));
    }

    #[test]
    fn a_captured_monitor_covers_its_windows_and_gamereader_only() {
        let scope = ForegroundScope::Monitor { id: Some(7) };
        assert!(scope.covers(GAME, OWN, |id| id == Some(7)));
        assert!(!scope.covers(BROWSER, OWN, |_| false));
        assert!(scope.covers(OWN, OWN, |_| false));
    }

    #[test]
    fn targets_without_a_desktop_window_cover_everything() {
        let device = CaptureTarget::Device {
            id: "device".to_owned(),
            name: "Capture card".to_owned(),
        };
        let scope = ForegroundScope::for_target(&device);
        assert!(scope.is_anywhere());
        assert_eq!(scope.covers_foreground(), Some(true));
    }

    #[test]
    fn a_window_that_is_gone_keeps_the_shortcuts_working() {
        let gone = CaptureTarget::Window {
            hwnd: 0,
            title: "Closed game".to_owned(),
        };
        assert!(ForegroundScope::for_target(&gone).is_anywhere());
    }

    #[test]
    fn display_targets_keep_the_selected_monitor() {
        assert_eq!(
            ForegroundScope::for_target(&CaptureTarget::Primary),
            ForegroundScope::Monitor { id: None }
        );
        assert_eq!(
            ForegroundScope::for_target(&CaptureTarget::Monitor { id: 7 }),
            ForegroundScope::Monitor { id: Some(7) }
        );
    }
}
