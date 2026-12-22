use serde::{Deserialize, Serialize};
use specta::Type;

use crate::roi::PixelRect;
use crate::serde_helpers::serialize_u64_as_u32;

/// The image source the OCR provider captures. Variants are resolved to the
/// same pixel-coordinate space before per-ROI scaling kicks in:
///
/// * `Primary` — the primary monitor. The composition root resolves the
///   actual handle at session start.
/// * `Monitor { id }` — a non-primary monitor by its Win32 HMONITOR id.
/// * `Window { hwnd, title }` — an app window by its Win32 HWND (used for
///   fullscreen and borderless-windowed games that are not capturable via
///   monitor-region capture). `title` is remembered so the provider can
///   identify the selected window after a re-create event.
/// * `Device { id, name }` — a video capture device (capture card / USB
///   grabber) by its OS device path. The game runs on another machine or a
///   console, so this target has no on-screen position.
/// * `Portal { id, name }` — an opaque, already-authorized XDG desktop-portal
///   ScreenCast source. The id is minted by `select_portal_capture_target` and
///   resolves against the process-wide portal registry; it is not a monitor,
///   window or device identifier. The name is display-only. Linux uses this
///   target instead of the direct variants.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CaptureTarget {
    /// The primary monitor. The composition root resolves the actual handle
    /// at session start.
    #[default]
    Primary,
    /// A non-primary monitor by its Win32 HMONITOR id.
    Monitor {
        /// Win32 monitor id (HMONITOR).
        id: u32,
    },
    /// An app window by its Win32 HWND (used for fullscreen and
    /// borderless-windowed games that are not capturable via
    /// monitor-region capture). `title` is remembered so the provider can
    /// identify the selected window after a re-create event.
    Window {
        /// 64-bit HWND. Serialize as `u32` (JS safe-integer range); above
        /// `u32::MAX` the value is clamped — the sesja page only needs
        /// uniqueness, not absolute pointer values. tauri-specta forbids
        /// `u64` payload types.
        #[serde(serialize_with = "serialize_u64_as_u32")]
        #[specta(type = u32)]
        hwnd: u64,
        /// Window title at the moment of selection — used to re-identify
        /// the window after a re-create event.
        title: String,
    },
    /// A video capture device (HDMI capture card, USB grabber) by its OS
    /// device path — on Windows the Media Foundation symbolic link. Frames
    /// come from the device stream, not from the desktop.
    Device {
        /// Stable OS device path used to open the device.
        id: String,
        /// Friendly name at the moment of selection, for display and logs.
        name: String,
    },
    /// An XDG desktop-portal ScreenCast source selected by the user. The id
    /// is an opaque handle into the live portal session registry; `name` is a
    /// human-readable label for the picker and logs. Only Linux emits this
    /// variant, and only while the authorized stream is alive.
    Portal {
        /// Opaque portal-session handle minted by the selection command.
        id: String,
        /// Display label reported by the selection command.
        name: String,
    },
}

/// Resolved geometry for a chosen capture target. Computed once when the
/// picker closes (`get_capture_target_info`) and refreshed from the live Win32
/// target geometry when the capture session needs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CaptureTargetInfo {
    /// The target this info describes.
    pub target: CaptureTarget,
    /// Physical width of the target in pixels.
    pub width: u32,
    /// Physical height of the target in pixels.
    pub height: u32,
}

/// One enumerated monitor — what the Sesja page's capture-target picker
/// renders when the user chooses between screens. Fields come from the Win32
/// monitor enumeration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct MonitorInfo {
    /// Win32 HMONITOR id, used to construct a `CaptureTarget::Monitor { id }`.
    pub id: u32,
    /// Human-readable monitor name when available, otherwise a fallback
    /// like "Monitor 1".
    pub name: String,
    /// Physical width of the monitor in pixels.
    pub width: u32,
    /// Physical height of the monitor in pixels.
    pub height: u32,
    /// Whether this monitor is the primary display.
    pub is_primary: bool,
}

/// One picker thumbnail result. Platform adapters fill `jpeg_base64` on
/// success and `error` on a per-target failure; one failure never fails the
/// whole batch. The Tauri command turns this into a `data:` URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CaptureThumbnail {
    /// The target this thumbnail describes.
    pub target: CaptureTarget,
    /// Base64-encoded JPEG without a `data:` prefix.
    pub jpeg_base64: Option<String>,
    /// Why this target could not be captured, when it failed.
    pub error: Option<String>,
}

/// One enumerated video capture device — what the capture-target picker
/// renders under "Karty przechwytywania".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CaptureDeviceInfo {
    /// OS device path, used to construct a `CaptureTarget::Device { id, .. }`.
    pub id: String,
    /// Human-readable device name reported by the driver.
    pub name: String,
}

/// One enumerated window — what the Sesja page's "Wybrane okno aplikacji"
/// picker renders. Fields come from the Win32 top-level window enumeration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct WindowInfo {
    /// 64-bit HWND. Serialize as `u32` (JS safe-integer range); see
    /// `CaptureTarget::Window::hwnd` for the same approach.
    #[serde(serialize_with = "serialize_u64_as_u32")]
    #[specta(type = u32)]
    pub hwnd: u64,
    /// Window title at enumeration time.
    pub title: String,
    /// Process / module name owning the window.
    pub app_name: String,
    /// Process id owning the window.
    pub pid: u32,
    /// Window geometry in physical pixels, when available. For a minimized window this is
    /// its *restored* placement, not the off-screen placeholder Windows reports while it is
    /// iconic.
    pub geometry: Option<PixelRect>,
    /// Whether the window is currently minimized. Still a valid session target — a hook
    /// session injects by pid regardless, and an OCR session captures once the user brings
    /// the game back up — but it cannot produce a picker thumbnail while iconic.
    pub minimized: bool,
}

#[cfg(test)]
mod tests {
    use super::CaptureTarget;

    #[test]
    fn default_is_primary() {
        assert_eq!(CaptureTarget::default(), CaptureTarget::Primary);
    }

    #[test]
    fn window_round_trip_via_json() {
        let target = CaptureTarget::Window {
            hwnd: 0xdead_beef,
            title: "Witcher 3".into(),
        };
        let json = serde_json::to_string(&target).unwrap();
        let parsed: CaptureTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(target, parsed);
    }

    #[test]
    fn device_round_trip_uses_device_kind() {
        let target = CaptureTarget::Device {
            id: r"\\?\usb#vid_0fd9&pid_006a".into(),
            name: "Game Capture HD60 S+".into(),
        };
        let json = serde_json::to_string(&target).unwrap();
        assert!(json.starts_with(r#"{"kind":"device""#), "{json}");
        let parsed: CaptureTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(target, parsed);
    }

    #[test]
    fn monitor_round_trip_via_json() {
        let target = CaptureTarget::Monitor { id: 7 };
        let json = serde_json::to_string(&target).unwrap();
        let parsed: CaptureTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(target, parsed);
    }

    #[test]
    fn portal_round_trip_keeps_the_opaque_handle() {
        let target = CaptureTarget::Portal {
            id: "portal-7d3a".into(),
            name: "Monitor 1".into(),
        };
        let json = serde_json::to_string(&target).unwrap();
        assert!(json.starts_with(r#"{"kind":"portal""#), "{json}");
        let parsed: CaptureTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(target, parsed);
    }
}
