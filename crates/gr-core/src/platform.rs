use serde::{Deserialize, Serialize};
use specta::Type;

/// What the running platform adapter actually supports.
///
/// The composition root reports this to the UI through
/// `get_platform_capabilities`; the frontend uses it instead of sniffing the
/// operating system. Values describe *available implementations*, not whether
/// an individual probe succeeded: a missing portal service is an operational
/// error from the portal command, never a silently "unsupported" capability.
///
/// Windows currently supports hooks, direct window/monitor capture, capture
/// devices and WASAPI ducking; its external overlay is a native egui window.
/// Linux supports the XDG desktop-portal ScreenCast path, has no hook runtime,
/// no capture-card path and a documented no-op ducking adapter. Its external
/// overlay is an X11 override-redirect window: native X11 uses it directly,
/// and Wayland uses it through XWayland when that display is actually
/// reachable (the Flatpak needs `--socket=x11`; `fallback-x11` is withheld
/// when Wayland is available). A session with no reachable X display reports a
/// precise reason instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PlatformCapabilities {
    /// Whether the HOOK subtitle provider and plugin injection are available.
    pub hooks_supported: bool,
    /// Whether an XDG desktop-portal ScreenCast source can be selected and
    /// captured. When true, direct window/monitor targets are not available.
    pub portal_capture_supported: bool,
    /// Whether video capture devices (capture cards / USB grabbers) can be
    /// enumerated and captured.
    pub capture_devices_supported: bool,
    /// Whether the audio ducking adapter can attenuate other applications.
    pub audio_ducking_supported: bool,
    /// Whether the external overlay presenter can be created on this
    /// platform. When false the UI must hide overlay controls and sessions
    /// must not require overlay geometry.
    pub external_overlay_supported: bool,
    /// Why [`Self::external_overlay_supported`] is false, when the platform
    /// can explain it precisely (missing compositor, Wayland positioning
    /// restrictions, unsupported target).
    ///
    /// `None` when the overlay is supported. This is a session capability,
    /// not an operational error: a supported overlay can still fail to place
    /// over one particular capture target, and that error is returned by the
    /// overlay command.
    pub external_overlay_reason: Option<String>,
}
