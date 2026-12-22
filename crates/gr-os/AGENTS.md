# AGENTS.md

`gr-os` — the only platform facade `gr-tauri` calls. It selects the Windows or
Linux adapter at compile time and provides explicit unsupported stubs for other
targets, so Tauri command bodies contain no target `cfg` branches.

## Contract

- `platform_capabilities()` — returns `gr_core::PlatformCapabilities`. Windows
  claims hooks, capture cards, WASAPI ducking and the external overlay; Linux
  claims the portal ScreenCast path and the external overlay when it has a
  native X11 compositor or a reachable XWayland display, with a precise
  `external_overlay_reason` otherwise. Other targets claim nothing.
- `screen_capture()` — builds the process-lifetime `Arc<dyn ScreenCapture>`.
  Windows returns the GPU capture facade; Linux returns the stateless
  portal-backed adapter; other targets return `gr_ocr::NoopCapture`.
- `list_windows` / `list_monitors` / `list_capture_devices` — direct enumeration.
  Linux returns empty lists by design: the portal picker is the only source
  selector. `capture_thumbnails` delegates to the Windows picker batch or the
  Linux portal thumbnail path and preserves the per-target error contract.
- `target_info` / `process_id_for_window` — fresh geometry and window owner.
- `store_update_source(window)` — Microsoft Store `UpdateSource` on Windows, `None`
  elsewhere. Only meaningful when `packaged_storage_root` found a package.
- `new_audio_ducking(scope, journal)` — Windows WASAPI; a local no-op elsewhere.
  `recover_ducked_volumes` is a no-op where nothing can be ducked.
- `packaged_storage_root()` — Windows Store `LocalState`; `None` on Linux because
  a Flatpak's XDG data directory is already app-private.
- `target_geometry()` — Windows live screen geometry; Linux uses the live
  portal session's monitor rectangle when an overlay transport exists (native
  X11 or XWayland) and returns a precise reason for window/virtual sources or
  a session with no reachable X display. Other targets get an error-returning
  stub.
- `LinuxTray`, `TraySpec`, `TrayEntry`, `TrayImage`, `TrayEvent` — Linux-only
  re-exports of the `gr-os-linux` tray. Other platforms use Tauri's tray.
- `overlay_requires_xwayland()` — true only on a Wayland session whose overlay
  transport is XWayland. The composition root passes it to
  `EguiOverlayPresenter::new_with_xwayland` so winit is forced onto X11 while
  global shortcuts remain on the Wayland portal.
- `shortcut_backend()` — selects `Native` (the existing Tauri plugin) on
  Windows/macOS/Linux X11, `Portal` on Linux Wayland, and `Unsupported` when no
  graphical session exists. It never reads `DISPLAY` directly.
- `ForegroundScope` — whether the foreground window belongs to a capture target.
  Windows delegates to `gr-os-windows`; elsewhere every window is in scope,
  because a portal source does not expose the focused window.
- `PortalShortcuts` — opaque handle to the Linux GlobalShortcuts worker;
  `start`/`reregister` are no-ops-with-error on other targets so the composition
  root has no target `cfg` branches. `reregister` returns an error when a dead
  worker cannot be respawned; the adapter respawns a closed command channel
  with the latest settings so the retry path can recover.
- `select_portal_capture_target` / `close_portal_capture_target` — Linux only;
  other targets return a clear error / a no-op close.
- `release_portal_capture_target(id)` — exact-handle release used by native
  session teardown and startup rollback. Returns `true` only when it closed the
  live selection; a newer selection is left untouched and reported as `false`.
  Errors are bounded compositor-close failures after the handle left the
  registry. Non-Linux targets return `false`.

## Rules

- `src/lib.rs` is a module map only. One concern per file.
- The capability report describes what this session can implement: X11 +
  compositor is the only Linux overlay configuration. Missing portal service,
  cancelled picker, revoked stream, dismissed shortcut dialog and failed
  registration are operational errors/statuses, never capability downgrades.
- All target/session selection stays here or in the adapter crates. Tauri
  commands must not branch on `target_os` or read `DISPLAY`/`WAYLAND_DISPLAY`.
- Windows behaviour must not change when adding a Linux path: keep delegating to
  `gr-os-windows` without reimplementing its capture/ducking rules here.
