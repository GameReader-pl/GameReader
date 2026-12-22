#![allow(unsafe_code)]
//! Session-log description of the game window's display mode.
//!
//! Whether a game runs fullscreen, borderless or windowed decides whether its
//! frames pass through desktop composition, which WGC and DXGI depend on.
//! Players rarely know which mode they picked, so the session states it.
//! `DEBUG` (developer mode only), skipped when that level is off.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_BUSY, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW, GWL_STYLE, WS_CAPTION, WS_POPUP,
};

use super::geometry::{resolve_monitor, window_on_monitor, window_rect, MonitorGeometry};
use super::SessionKey;

/// How a window relates to the monitor it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplayMode {
    /// Covers the whole monitor without a title bar: fullscreen or borderless.
    FullscreenOrBorderless,
    /// Covers the whole monitor but still has a title bar (maximized window).
    MaximizedWindow,
    /// Smaller than the monitor.
    Windowed,
}

fn display_mode(window: RECT, monitor: MonitorGeometry, has_caption: bool) -> DisplayMode {
    let monitor_right = monitor.left.saturating_add_unsigned(monitor.width);
    let monitor_bottom = monitor.top.saturating_add_unsigned(monitor.height);
    let covers = window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor_right
        && window.bottom >= monitor_bottom;
    match (covers, has_caption) {
        (true, false) => DisplayMode::FullscreenOrBorderless,
        (true, true) => DisplayMode::MaximizedWindow,
        (false, _) => DisplayMode::Windowed,
    }
}

/// The shell's own view: `QUNS_RUNNING_D3D_FULL_SCREEN` means an app holds
/// exclusive Direct3D fullscreen, which bypasses desktop composition.
fn shell_state() -> Result<&'static str, String> {
    // SAFETY: plain query with no arguments to keep alive.
    let state: QUERY_USER_NOTIFICATION_STATE =
        unsafe { SHQueryUserNotificationState() }.map_err(|error| error.to_string())?;
    Ok(match state {
        QUNS_RUNNING_D3D_FULL_SCREEN => "d3d_exclusive_fullscreen",
        QUNS_BUSY => "fullscreen_app",
        QUNS_PRESENTATION_MODE => "presentation_mode",
        _ => "normal",
    })
}

fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer is valid writable storage for its whole length.
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// Logs the display mode of the captured window, or for a monitor target of
/// the foreground window on that monitor (the game the player is in).
pub(crate) fn log_target_window(key: SessionKey) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    // SAFETY: plain query; the returned handle is only read.
    let foreground = unsafe { GetForegroundWindow() };
    let resolved = match key {
        SessionKey::Window { hwnd } => {
            window_on_monitor(hwnd).map(|window| (hwnd, window.monitor, "capture_target"))
        }
        SessionKey::Monitor { id } => resolve_monitor(id)
            .map(|monitor| (foreground.0 as usize as u64, monitor, "foreground_window")),
    };
    let (hwnd, monitor, role) = match resolved {
        Ok(resolved) => resolved,
        Err(error) => {
            tracing::debug!(target = ?key, %error, "could not resolve the game window");
            return;
        }
    };
    let rect = match window_rect(hwnd) {
        Ok(rect) => rect,
        Err(error) => {
            tracing::debug!(target = ?key, %error, "could not read the game window rectangle");
            return;
        }
    };
    let handle = super::geometry::hwnd_from_u64(hwnd);
    // SAFETY: the handle was validated by `window_rect`; reading its style has no side effects.
    let style = unsafe { GetWindowLongPtrW(handle, GWL_STYLE) } as u32;
    let has_caption = style & WS_CAPTION.0 == WS_CAPTION.0;
    // For a monitor target the foreground window may sit on another screen;
    // then its display mode says nothing about the captured monitor.
    let on_target_monitor =
        window_on_monitor(hwnd).is_ok_and(|window| window.monitor.identity() == monitor.identity());
    let shell = shell_state().unwrap_or_else(|error| {
        tracing::debug!(%error, "shell notification state unavailable");
        "unknown"
    });
    tracing::debug!(
        target = ?key,
        role,
        on_target_monitor,
        title = %window_title(handle),
        display_mode = ?display_mode(rect, monitor, has_caption),
        has_caption,
        popup = style & WS_POPUP.0 != 0,
        is_foreground = handle == foreground,
        window_rect = format_args!("{},{} {}x{}", rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top),
        monitor_rect = format_args!("{},{} {}x{}", monitor.left, monitor.top, monitor.width, monitor.height),
        shell_state = shell,
        "game window display mode"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor() -> MonitorGeometry {
        MonitorGeometry::for_test(0, 0, 1920, 1080)
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_captionless_window_covering_the_monitor_is_fullscreen_or_borderless() {
        assert_eq!(
            display_mode(rect(0, 0, 1920, 1080), monitor(), false),
            DisplayMode::FullscreenOrBorderless
        );
    }

    #[test]
    fn a_maximized_window_keeps_its_caption() {
        // Maximized windows overhang the monitor by their invisible borders.
        assert_eq!(
            display_mode(rect(-8, -8, 1928, 1088), monitor(), true),
            DisplayMode::MaximizedWindow
        );
    }

    #[test]
    fn a_smaller_window_is_windowed() {
        assert_eq!(
            display_mode(rect(100, 100, 1380, 820), monitor(), true),
            DisplayMode::Windowed
        );
    }
}
