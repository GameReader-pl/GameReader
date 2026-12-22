//! Graphical-session detection and the limits it imposes.
//!
//! X11 and Wayland expose very different global-input and window-management
//! guarantees. The capability report and the shortcut facade use this module
//! instead of guessing from `DISPLAY`, which is present under XWayland even
//! when the real session is Wayland.

use std::env;

/// The graphical session GameReader is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicalSession {
    /// A native X11 session (including an X11 Flatpak using `fallback-x11`).
    X11,
    /// A native Wayland session (including XWayland being present).
    Wayland,
    /// Neither environment identifies a session.
    Unknown,
}

/// What global shortcut transport this session should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutTransport {
    /// The existing `tauri-plugin-global-shortcut` X11/Windows/macOS path.
    Native,
    /// The XDG desktop-portal GlobalShortcuts path.
    Portal,
    /// No transport can work in this environment.
    Unsupported(&'static str),
}

/// How the external overlay can be presented in this session.
///
/// Both variants use the same X11 override-redirect presenter. The distinction
/// is diagnostic: on Wayland the X11 connection is XWayland, so winit must be
/// forced onto its X11 backend explicitly. Keeping the transport separate from
/// [`GraphicalSession`] is what lets global shortcuts stay on the Wayland
/// portal while the overlay uses XWayland; the two do not share a backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayTransport {
    /// A native X11 session.
    X11,
    /// The Wayland session's XWayland display.
    WaylandX11,
}

/// Detects the running session from the process environment.
///
/// `WAYLAND_DISPLAY`/`XDG_SESSION_TYPE=wayland` take precedence over
/// `DISPLAY`: an XWayland client still has `DISPLAY` set, but X11 key grabs do
/// not receive global input under the Wayland compositor.
#[must_use]
pub fn graphical_session() -> GraphicalSession {
    detect_session(
        env::var("XDG_SESSION_TYPE").ok().as_deref(),
        env::var("WAYLAND_DISPLAY").ok().as_deref(),
        env::var("DISPLAY").ok().as_deref(),
    )
}

fn detect_session(
    session_type: Option<&str>,
    wayland_display: Option<&str>,
    display: Option<&str>,
) -> GraphicalSession {
    let wayland_session = wayland_display.is_some_and(|value| !value.is_empty())
        || session_type.is_some_and(|value| value.eq_ignore_ascii_case("wayland"));
    if wayland_session {
        return GraphicalSession::Wayland;
    }
    if display.is_some_and(|value| !value.is_empty()) {
        return GraphicalSession::X11;
    }
    GraphicalSession::Unknown
}

/// Picks the shortcut transport for this session.
#[must_use]
pub fn shortcut_transport() -> ShortcutTransport {
    shortcut_transport_for(graphical_session())
}

pub(crate) fn shortcut_transport_for(session: GraphicalSession) -> ShortcutTransport {
    match session {
        // X11 key grabs via global-hotkey are the established working path,
        // including an X11 Flatpak using fallback-x11.
        GraphicalSession::X11 => ShortcutTransport::Native,
        // Wayland has no app-controlled global key grab. The portal is the
        // only honest path, even when XWayland (and DISPLAY) happens to exist.
        GraphicalSession::Wayland => ShortcutTransport::Portal,
        GraphicalSession::Unknown => ShortcutTransport::Unsupported(
            "neither X11 nor Wayland is available; global shortcuts cannot be registered",
        ),
    }
}

/// Whether the X11 session has a compositing manager.
///
/// Per-pixel transparency needs a compositor. Without one the overlay window
/// is an opaque black rectangle, so the capability must stay off rather than
/// claiming an overlay that would hide the game. The check is the EWMH
/// `_NET_WM_CM_S<screen>` selection owner, which is the same signal desktop
/// toolkits use.
///
/// Only meaningful for a native X11 session. On Wayland the XWayland server is
/// not the compositor, so this must not be used to decide whether Mutter/KWin
/// will composite the overlay.
#[cfg(target_os = "linux")]
#[must_use]
pub fn x11_compositor_available() -> bool {
    use x11rb::protocol::xproto::ConnectionExt;

    let Ok((connection, screen)) = x11rb::connect(None) else {
        return false;
    };
    let atom_name = format!("_NET_WM_CM_S{screen}");
    let Ok(atom_cookie) = connection.intern_atom(false, atom_name.as_bytes()) else {
        return false;
    };
    let Ok(atom_reply) = atom_cookie.reply() else {
        return false;
    };
    if atom_reply.atom == x11rb::NONE {
        return false;
    }
    let Ok(owner_cookie) = connection.get_selection_owner(atom_reply.atom) else {
        return false;
    };
    owner_cookie
        .reply()
        .map(|reply| reply.owner != x11rb::NONE)
        .unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn x11_compositor_available() -> bool {
    false
}

/// Whether an X11 server is actually reachable from this process.
///
/// This is deliberately a real connection attempt, not a `DISPLAY` check.
/// Flatpak with `--socket=wayland` still exports no X11 socket even though the
/// host session has XWayland; only an explicit `--socket=x11` makes this
/// succeed. A `DISPLAY` variable pointing at a socket the sandbox cannot open
/// (or cannot authenticate to) must not enable the overlay.
#[cfg(target_os = "linux")]
#[must_use]
pub fn x11_display_reachable() -> bool {
    if env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
        return false;
    }
    x11rb::connect(None).is_ok()
}

#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn x11_display_reachable() -> bool {
    false
}

/// How the external overlay can be presented, or a precise reason why not.
///
/// The presenter is X11-only: it needs global window coordinates from the
/// portal and the ability to position a click-through, focus-free,
/// override-redirect window above the game. A native X11 session provides
/// that directly. A Wayland session provides it through XWayland, which
/// Mutter/KWin composite as an override-redirect X window above native
/// Wayland toplevels; winit must be forced to its X11 backend there. A
/// compositor with no reachable XWayland socket gets an explicit reason rather
/// than a `DISPLAY`-based guess.
///
/// Wayland's own `zwlr_layer_shell_v1` path is not implemented here: Mutter
/// still does not expose it, and it cannot be tested on this desktop. That is
/// a documented future adapter, not a silent "Wayland unsupported" claim.
pub fn overlay_transport() -> Result<OverlayTransport, String> {
    let session = graphical_session();
    let x11_reachable = match session {
        GraphicalSession::X11 | GraphicalSession::Wayland => x11_display_reachable(),
        GraphicalSession::Unknown => false,
    };
    let compositor = if session == GraphicalSession::X11 {
        x11_reachable && x11_compositor_available()
    } else {
        false
    };
    overlay_transport_for(session, compositor, x11_reachable)
}

/// Whether the external overlay has a usable transport in this session.
///
/// Kept as the small public gate used by capabilities and target geometry;
/// callers that need to choose the winit backend should use
/// [`overlay_transport`].
pub fn overlay_support() -> Result<(), String> {
    overlay_transport().map(|_| ())
}

fn overlay_transport_for(
    session: GraphicalSession,
    compositor: bool,
    x11_reachable: bool,
) -> Result<OverlayTransport, String> {
    match session {
        GraphicalSession::X11 if compositor => Ok(OverlayTransport::X11),
        GraphicalSession::X11 => Err(
            "this X11 session has no compositing manager; the overlay needs per-pixel transparency"
                .to_owned(),
        ),
        GraphicalSession::Wayland if x11_reachable => Ok(OverlayTransport::WaylandX11),
        GraphicalSession::Wayland => Err(
            "this Wayland session has no reachable XWayland display; the external overlay uses an X11 override-redirect window, and the Flatpak sandbox must grant the X11 socket (`--socket=x11`) for it to be available"
                .to_owned(),
        ),
        GraphicalSession::Unknown => Err(
            "no X11 or Wayland graphical session is available for the external overlay".to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_wins_over_xwayland_display() {
        assert_eq!(
            detect_session(Some("wayland"), Some("wayland-0"), Some(":0")),
            GraphicalSession::Wayland
        );
        assert_eq!(
            detect_session(None, Some("wayland-1"), Some(":0")),
            GraphicalSession::Wayland
        );
        assert_eq!(
            detect_session(Some("wayland"), None, Some(":0")),
            GraphicalSession::Wayland
        );
    }

    #[test]
    fn x11_is_only_selected_without_a_wayland_marker() {
        assert_eq!(
            detect_session(Some("x11"), None, Some(":0")),
            GraphicalSession::X11
        );
        assert_eq!(
            detect_session(None, None, Some(":0")),
            GraphicalSession::X11
        );
        assert_eq!(
            detect_session(Some("x11"), None, None),
            GraphicalSession::Unknown
        );
    }

    #[test]
    fn x11_overlay_requires_a_compositor() {
        assert_eq!(
            overlay_transport_for(GraphicalSession::X11, true, true),
            Ok(OverlayTransport::X11)
        );
        assert!(overlay_transport_for(GraphicalSession::X11, false, true)
            .unwrap_err()
            .contains("compositing manager"));
    }

    #[test]
    fn wayland_overlay_uses_xwayland_only_when_it_is_reachable() {
        assert_eq!(
            overlay_transport_for(GraphicalSession::Wayland, false, true),
            Ok(OverlayTransport::WaylandX11)
        );
        let reason = overlay_transport_for(GraphicalSession::Wayland, false, false).unwrap_err();
        assert!(reason.contains("XWayland"), "{reason}");
        assert!(reason.contains("--socket=x11"), "{reason}");
    }

    #[test]
    fn unknown_session_has_no_overlay_transport() {
        let reason = overlay_transport_for(GraphicalSession::Unknown, false, false).unwrap_err();
        assert!(reason.contains("no X11 or Wayland"), "{reason}");
    }

    #[test]
    fn transport_never_uses_x11_under_wayland() {
        assert_eq!(
            shortcut_transport_for(GraphicalSession::Wayland),
            ShortcutTransport::Portal
        );
        assert_eq!(
            shortcut_transport_for(GraphicalSession::X11),
            ShortcutTransport::Native
        );
        assert!(matches!(
            shortcut_transport_for(GraphicalSession::Unknown),
            ShortcutTransport::Unsupported(_)
        ));
    }

    // Keep the public function's mapping honest without depending on the CI
    // host's display environment: it must be exactly the pure mapping above.
    #[test]
    fn public_transport_matches_detected_session() {
        assert_eq!(
            shortcut_transport(),
            shortcut_transport_for(graphical_session())
        );
    }
}
