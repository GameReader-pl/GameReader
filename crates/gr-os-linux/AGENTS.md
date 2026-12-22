# AGENTS.md

`gr-os-linux` — Linux portal ScreenCast capture for OCR. It is compiled only on
Linux; other targets get a small unsupported stub so the workspace still builds.
The real implementation is selected by `gr-os`.

## File layout

`src/lib.rs` is a module map only — `mod` declarations and re-exports. It must
stay code-free.

- `src/capabilities.rs` — `capabilities()`, the Linux report exposed to
  `gr-os`: portal ScreenCast, plus the external overlay when the session has a
  native X11 compositor or a reachable XWayland display. Hooks, capture cards
  and ducking remain unavailable. `external_overlay_reason` carries the precise
  no-compositor/no-XWayland explanation. This is a session capability, not a
  health probe: a missing portal service or cancelled picker never changes it.
- `src/session.rs` — `graphical_session()` (`X11`/`Wayland`/`Unknown`),
  `shortcut_transport()` (native X11 grab vs GlobalShortcuts portal),
  `overlay_transport()` (native X11 vs XWayland),
  `x11_compositor_available()` (EWMH `_NET_WM_CM_Sn` selection owner) and
  `x11_display_reachable()` (a real connection attempt, not a `DISPLAY`
  string check). `WAYLAND_DISPLAY`/`XDG_SESSION_TYPE=wayland` wins over
  `DISPLAY`, so XWayland never selects the native X11 shortcut path; the
  overlay transport is separate and may use that same XWayland display.
- `src/overlay_geometry/` — `LinuxTargetGeometry`, the `TargetGeometry`
  adapter used by `gr-overlay`, plus `mapping.rs` (pure compositor→X11 proof)
  and `x11.rs` (live RandR enumeration). `overlay_rect(id)` supplies the
  compositor-space rectangle; the adapter queries the current X11 monitor
  layout and accepts only an exact monitor match, or an integer 2×–4× scale
  when there is a single output. Mixed/fractional-scale, union-desktop and
  stale layouts are refused with an actionable reason, never placed by
  guesswork. Window/virtual sources return their precise reason.

- `src/tray/` — the system tray as a freedesktop StatusNotifierItem (`ksni`,
  `async-io`, own thread). `spec.rs` holds the public menu/icon/event types,
  `item.rs` the `ksni::Tray` implementation, `handle.rs` `LinuxTray`. It must
  keep `disable_dbus_name(true)`: the Flatpak sandbox refuses the
  `org.kde.StatusNotifierItem-*` name, which is also why `tray-icon`'s own
  `ksni` backend cannot be used. Do not add `libayatana-appindicator`; it needs
  the GPL-3.0-only `libayatana-indicator`. Event callbacks run on the tray
  thread and must hand work to the main thread without calling back into the
  tray. Linux CI runs `tests/tray_status_notifier.rs` with `--include-ignored`
  inside `dbus-run-session` on native and full PRs. It checks registration, icon bytes,
  activation, menu state and tooltip.
- `src/shortcuts/` — XDG `GlobalShortcuts` backend. `mod.rs` owns the
  long-lived worker handle; `accelerator.rs` maps persisted Tauri accelerators
  to the XDG shortcut spec; `activation.rs` enforces one-shot/duplicate
  suppression; `plan.rs` projects portal responses onto
  `gr_core::ShortcutStatus`; `worker.rs` owns the D-Bus session, rebind/teardown
  and stale-session filtering.
- `src/portal/mod.rs` — process-wide selection registry. Owns one
  `ashpd::desktop::Session<Screencast>`, the `PortalStream` thread and the
  `FrameStore`; it also stores the `Stream::position()`/`size()` pair and
  source type for overlay placement. `select()` serializes concurrent
  selections, closes the previous source first, calls `SelectSources`
  (monitor/window/virtual, `multiple=false`, cursor hidden,
  `PersistMode::DoNot`) then `Start` and `OpenPipeWireRemote`, starts the
  consumer, and waits for the first negotiated frame (8 s) before returning
  `CaptureTarget::Portal { id, name }`. `overlay_rect(id)` returns the cached
  **compositor-coordinate** monitor rectangle or a source-specific reason; it
  is not an X11 pixel rectangle (see `overlay_geometry`). `close(id)` is idempotent for an
  already-closed selection and rejects a different live handle. `release(id)` is
  the native-session variant: it returns `true` when it took and closed that
  exact live handle and `false` when the handle was already gone or a newer
  selection replaced it (the newer one is untouched). Both paths remove the
  registry entry before awaiting the bounded D-Bus close; a compositor close
  failure is returned as an error even though the handle is already consumed.
- `src/portal/stream.rs` — the dedicated PipeWire thread. It creates its own
  main loop/context, connects with `connect_fd`, subscribes only to packed
  RGBA/RGBx/BGRx/BGRA/RGB/BGR/YUY2, validates stride/size on every buffer, and
  publishes one converted frame to the store. `pipewire::channel` is the
  cooperative stop path; `PortalStream::Drop` sends it and joins. State errors
  and disconnects close the store and quit the loop. Never queue frames: the
  store has one slot, replaced under a lock, so memory does not grow with time.
  Only 8-bit formats are offered, so an HDR desktop arrives already mapped to
  SDR by the compositor; the `portal stream format negotiated` debug log
  records the format and colorimetry (see `docs/linux.md`, HDR desktops).
  Conversion is throttled to one frame per 80 ms (OCR reads at 4–10 Hz); all
  other buffers are dequeued and returned unread. The converter asks the store
  for its recycled frame buffer before each conversion, so a steady stream does
  not allocate and then copy a second full-resolution frame per tick.
- `src/frame.rs` — module map for frame negotiation/conversion; no code.
- `src/frame/format.rs` — `PixelFormat`, `FrameFormat`, `MAX_DIMENSION` and
  `MAX_FRAME_BYTES`. `validate` bounds the source buffer **and** the converted
  RGBA byte count with checked arithmetic before the stream reads a pixel or the
  converter allocates, so a packed layout that expands (RGB→RGBA, YUY2 pair→two
  RGBA pixels) cannot exceed the documented 256 MiB frame cap. A format with no
  converter must be rejected, not approximated.
- `src/frame/convert.rs` — pure `to_rgba_into` conversion and BT.601 YUY2
  helpers. This is the only place that understands pixel layout and row stride;
  the caller supplies the destination buffer so an 80 ms conversion can reuse
  the previous frame's allocation. `to_rgba` is a test-only allocating wrapper.
  Unit tests cover padded rows, swizzles, YUY2 pairs/odd widths, short buffers,
  invalid dimensions, buffer reuse and the pre-read output-cap rejection
  (including the 512 MiB YUY2 and expanding-RGB cases without allocating them).
- `src/frame/store.rs` — `Frame` plus the single-slot `FrameStore` that publishes
  format/frame pairs and stream state. `Frame` holds `Arc<Vec<u8>>`, so
  publishing the converter's allocation does not copy a second full frame. The
  store keeps at most one recycled buffer and hands it back only when the
  previous frame has no other reader (`Arc::try_unwrap`); a frame still held by
  `frame_region`/a thumbnail is never stolen. Tests cover latest-frame
  replacement, spare recycling, a held frame staying live, closed-stream errors
  and format publication.
- Frame-buffer reuse is a measured memory requirement, not a micro-optimisation.
  On the 2560x1440 RGBA active-OCR profile (24-caption sequence, isolated
  synthetic portal, exact base `a008741`), publishing the converter allocation
  without an `Arc<[u8]>` copy and recycling the previous buffer measured
  472.9 -> 433.5 MiB active main-process PSS at 60 s (two fix runs: 433.2 and
  433.7) and 461.0 -> 427.3 MiB at 5 min; the mimalloc mapping fell from 168.5
  to 123.2 MiB at 60 s. OCR text set, mean confidence (0.989) and fuzzy score
  (1.0) were unchanged, and CPU stayed within 2.46-2.48 vs 2.50-2.51 cores.
  Keep the one-spare/unique-reader rule when editing this path; do not publish
  a second full-frame allocation per tick.
- `src/frame/region.rs` — `frame_region`, the ROI-copy path used by
  `capture_target_regions`. It copies only the requested rows out of a `Frame`'s
  shared RGBA buffer, with checked rectangle/buffer bounds before any read, so a
  full-screen `DynamicImage` is never materialised for a subtitle strip. Unit
  tests compare it with a full-image crop and reject out-of-frame/malformed
  rectangles.
- `src/capture.rs` — `LinuxCapture: ScreenCapture`. `target_info` resolves the
  live handle, `capture_full_target` materialises the newest full frame, and
  `capture_target_regions` delegates each requested ROI to
  `frame/region.rs`. Both project through `RoiSpec::to_pixels`. Direct
  monitor/window targets are rejected with a message that points at the portal.
  Picker thumbnails use the same full frame, fit to `MAX_THUMB_WIDTH` (400) and
  JPEG-encode per target; one failure never fails the batch.
- `src/capture_fallback.rs` — non-Linux stub with the same public names.

## Shortcut lifecycle

- The portal allows only one `BindShortcuts` call per session. Re-registration
  closes the old session (dismissing its dialog) and creates a fresh one; never
  call `BindShortcuts` twice on the same session.
- `ShortcutStatus` is the contract, not a log line: pending while the portal
  dialog is open, active when every binding is bound, partial when the portal
  returns a subset, failed on cancellation/error, unsupported when the portal
  interface is missing. Per-binding reasons are preserved.
- `Activated`/`Deactivated`/`ShortcutsChanged`/`Closed` are subscribed
  **before** `BindShortcuts`/the approval wait. Buffered events are drained and
  replayed in timestamp order (press before release) so a one-shot gate cannot
  stick; every dispatched/changed event is filtered by the exact session
  handle.
- An already-completed registration `JoinHandle` is never awaited again by
  teardown. The supervisor keeps completed-vs-live ownership separate, so a
  missing portal/denial/disconnect/panic can be followed by repeated
  retry→success cycles.
- A portal disconnect publishes `failed` and stops the registration task; the
  worker stays alive for `retry_shortcut_registration` or a settings change.
  A panicked supervisor is caught and publishes `failed`. The
  `PortalShortcuts` handle reports `reregister` send/spawn failures and
  respawns a dead worker with the latest settings, so a retry cannot leave the
  UI on `pending`. Dropping the service asks the worker to close its portal
  session without blocking application shutdown on a user dialog.
- The portal's returned `trigger_description` goes into `active_trigger`; the
  user may have chosen a different key than the requested accelerator.

## Lifecycle rules

- Selection is always user-triggered. Do not enumerate or open a portal session
  at app start, on a timer, or to discover capabilities.
- Reuse one authorized stream for idle preview, geometry, ROI edits and a
  session. The frontend owns an **idle** selection and releases it with
  `close_portal_capture_target`. A session start consumes the exact handle:
  `gr-tauri`'s native lifecycle stops the provider first and then calls
  `release_portal_target(id)`, including for tray/Home stops and startup
  rollback. A stale release must never close a newer selection — `release`
  returns `false` in that case. Session stop never touches an idle source.
- The Tauri selection/close commands run in `gr-tauri`'s native transition and
  reject an operation while a session is active or being torn down, so a running
  capture cannot lose its stream. The transition is held across the picker/close
  platform operation, which is what prevents an idle-admitted selection from
  replacing a source accepted by a later start. The native release is the only
  close allowed during teardown.
- The first frame wait is the readiness proof: a portal that returns a stream but
  never negotiates a format is an error, not a zero-size target.
- Cancellation is an error with no session left behind. A revoked/stopped stream
  must make `target_info`/capture return the reason; keep the last frame only
  while the stream is healthy.
- `PipeWire` conversion runs on the capture thread, so keep per-frame work
  bounded. Do not add unbounded channels or per-frame logging.

## Permissions and dependencies

The Flatpak `finish-args` must retain only `--socket=wayland`, `--socket=x11`,
`--share=ipc`, `--device=dri`, `--socket=pulseaudio`, `--share=network`,
`--talk-name=org.freedesktop.portal.Desktop` and the notification/StatusNotifier
names. `--socket=x11` is deliberate: the external overlay is an X11
override-redirect window, and on Wayland it runs on XWayland. Do **not**
replace it with `--socket=fallback-x11`; Flatpak withholds fallback-x11 whenever
Wayland is available, so the overlay would be silently unreachable in the
shipped Wayland Flatpak. The capability check still requires a real X11
connection, so a host without XWayland gets a precise reason rather than a
broken window. The main window prefers Wayland; only the overlay forces X11.
The GlobalShortcuts backend uses the same portal talk-name as ScreenCast; do not
add host filesystem, session/system bus or broad portal permissions to make it
pass. The ScreenCast FD is the intended seam. PipeWire/SPA development headers
come from the SDK; `ashpd` is built with `screencast`, `global_shortcuts` and
`tokio`. `x11rb` is already in the workspace graph through winit and is used
directly for reachability/compositor detection and overlay re-raising; it adds
no offline-source crate.
