#![allow(unsafe_code)]

mod monitor_search;
pub(crate) use monitor_search::resolve_monitor;

use std::ffi::c_void;
use std::mem::size_of;

use gr_core::PixelRect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsWindow, MONITORINFOF_PRIMARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MonitorGeometry {
    handle: usize,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) is_primary: bool,
}

impl MonitorGeometry {
    #[cfg(test)]
    pub(crate) fn for_test(left: i32, top: i32, width: u32, height: u32) -> Self {
        Self {
            handle: 0,
            left,
            top,
            width,
            height,
            is_primary: true,
        }
    }

    pub(crate) fn hmonitor(self) -> HMONITOR {
        HMONITOR(self.handle as *mut c_void)
    }

    pub(crate) fn identity(self) -> usize {
        self.handle
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowOnMonitor {
    pub origin_x: u32,
    pub origin_y: u32,
    pub width: u32,
    pub height: u32,
    pub monitor_width: u32,
    pub monitor_height: u32,
}

impl WindowOnMonitor {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        win_x: i32,
        win_y: i32,
        win_w: u32,
        win_h: u32,
        mon_x: i32,
        mon_y: i32,
        mon_w: u32,
        mon_h: u32,
    ) -> Self {
        Self {
            origin_x: (win_x - mon_x).max(0) as u32,
            origin_y: (win_y - mon_y).max(0) as u32,
            width: win_w.max(1),
            height: win_h.max(1),
            monitor_width: mon_w.max(1),
            monitor_height: mon_h.max(1),
        }
    }

    #[must_use]
    pub fn full_rect(&self) -> PixelRect {
        self.clamp_rect(0, 0, self.width, self.height)
    }

    #[must_use]
    pub fn pixel_rect(&self, rect: &PixelRect) -> PixelRect {
        self.clamp_rect(
            rect.x.max(0) as u32,
            rect.y.max(0) as u32,
            rect.width,
            rect.height,
        )
    }

    fn clamp_rect(&self, x: u32, y: u32, width: u32, height: u32) -> PixelRect {
        let monitor_x = self
            .origin_x
            .saturating_add(x)
            .min(self.monitor_width.saturating_sub(1));
        let monitor_y = self
            .origin_y
            .saturating_add(y)
            .min(self.monitor_height.saturating_sub(1));
        PixelRect {
            x: monitor_x as i32,
            y: monitor_y as i32,
            width: width
                .min(self.monitor_width.saturating_sub(monitor_x))
                .max(1),
            height: height
                .min(self.monitor_height.saturating_sub(monitor_y))
                .max(1),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowGeometry {
    pub(crate) monitor: MonitorGeometry,
    pub(crate) projection: WindowOnMonitor,
}

/// Whether `hwnd` is currently minimized (iconic). Such a window has no on-screen pixels to
/// capture, and `GetWindowRect` reports the iconic placeholder rather than its real size, so
/// callers must gate on this before treating its dimensions as capturable.
pub(crate) fn window_is_minimized(hwnd: u64) -> bool {
    // SAFETY: `hwnd` is only queried for state; no ownership is transferred.
    unsafe { IsIconic(hwnd_from_u64(hwnd)) }.as_bool()
}

pub(crate) fn window_dims(hwnd: u64) -> Option<(u32, u32)> {
    let rect = window_rect(hwnd).ok()?;
    Some((rect_width(rect), rect_height(rect)))
}

pub(crate) fn window_on_monitor(hwnd: u64) -> Result<WindowGeometry, String> {
    window_geometry(hwnd, window_rect(hwnd)?)
}

pub(super) fn window_geometry(hwnd: u64, rect: RECT) -> Result<WindowGeometry, String> {
    let hwnd = hwnd_from_u64(hwnd);
    // SAFETY: `hwnd` is live and the function returns a borrowed monitor handle.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.0.is_null() {
        return Err("window is not associated with a monitor".to_owned());
    }
    let monitor = monitor_geometry(monitor)?;
    Ok(WindowGeometry {
        monitor,
        projection: WindowOnMonitor::new(
            rect.left,
            rect.top,
            rect_width(rect),
            rect_height(rect),
            monitor.left,
            monitor.top,
            monitor.width,
            monitor.height,
        ),
    })
}

pub(crate) fn hwnd_from_u64(hwnd: u64) -> HWND {
    HWND(hwnd as usize as *mut c_void)
}

pub(crate) fn window_rect(hwnd: u64) -> Result<RECT, String> {
    let hwnd = hwnd_from_u64(hwnd);
    // SAFETY: `hwnd` is only queried for liveness; no ownership is transferred.
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return Err("capture window is no longer available".to_owned());
    }
    let mut rect = RECT::default();
    // SAFETY: `rect` is valid writable storage and `hwnd` was checked above.
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|error| error.to_string())?;
    Ok(rect)
}

pub(crate) fn monitor_geometry(handle: HMONITOR) -> Result<MonitorGeometry, String> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has the required size and is valid writable storage.
    if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        return Err("GetMonitorInfoW failed".to_owned());
    }
    Ok(MonitorGeometry {
        handle: handle.0 as usize,
        left: info.rcMonitor.left,
        top: info.rcMonitor.top,
        width: rect_width(info.rcMonitor),
        height: rect_height(info.rcMonitor),
        is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

pub(super) fn rect_width(rect: RECT) -> u32 {
    i64::from(rect.right)
        .saturating_sub(i64::from(rect.left))
        .clamp(1, i64::from(u32::MAX)) as u32
}

pub(super) fn rect_height(rect: RECT) -> u32 {
    i64::from(rect.bottom)
        .saturating_sub(i64::from(rect.top))
        .clamp(1, i64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_rect_inside_monitor() {
        let geometry = WindowOnMonitor::new(100, 200, 800, 600, 0, 0, 1920, 1080);
        assert_eq!(
            geometry.full_rect(),
            PixelRect {
                x: 100,
                y: 200,
                width: 800,
                height: 600
            }
        );
    }

    #[test]
    fn full_rect_clamps_to_monitor_edges() {
        let geometry = WindowOnMonitor::new(1500, 800, 800, 600, 0, 0, 1920, 1080);
        assert_eq!(
            geometry.full_rect(),
            PixelRect {
                x: 1500,
                y: 800,
                width: 420,
                height: 280
            }
        );
    }

    #[test]
    fn full_rect_pins_origin_inside_monitor() {
        let geometry = WindowOnMonitor::new(2000, 1200, 800, 600, 0, 0, 1920, 1080);
        assert_eq!(
            geometry.full_rect(),
            PixelRect {
                x: 1919,
                y: 1079,
                width: 1,
                height: 1
            }
        );
    }

    #[test]
    fn pixel_rect_translates_and_clamps() {
        let geometry = WindowOnMonitor::new(1800, 0, 200, 100, 0, 0, 1920, 1080);
        let roi = PixelRect {
            x: 100,
            y: 0,
            width: 200,
            height: 100,
        };
        assert_eq!(
            geometry.pixel_rect(&roi),
            PixelRect {
                x: 1900,
                y: 0,
                width: 20,
                height: 100
            }
        );
    }

    #[test]
    fn zero_extents_have_one_pixel_floor() {
        let geometry = WindowOnMonitor::new(0, 0, 0, 0, 0, 0, 0, 0);
        assert_eq!(geometry.width, 1);
        assert_eq!(geometry.height, 1);
        assert_eq!(geometry.monitor_width, 1);
        assert_eq!(geometry.monitor_height, 1);
    }
}
