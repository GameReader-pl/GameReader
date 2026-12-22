# Linux delivery (OCR-only, Flatpak)

Linux support is **OCR-only**. Game hooks, plugin injection and Windows capture
cards are not part of the Linux build. The single Linux shipment format is a
Flatpak on the GNOME runtime.

## What works

| Capability | Linux value | Notes |
|---|---|---|
| OCR screen capture | yes | XDG desktop-portal ScreenCast + PipeWire |
| Direct window/monitor enumeration | no | source choice goes through the portal picker |
| Game hooks | no | rejected by `start_session` before pack/process work |
| Capture cards / V4L2 | no | `capture_devices_supported = false` |
| Audio ducking | no | documented no-op; `audio_ducking_supported = false` |
| Global shortcuts | X11 / Wayland | native X11 key grabs on X11; XDG `GlobalShortcuts` portal on Wayland and in the Flatpak sandbox |
| External overlay | X11 / Wayland via XWayland | portal monitor geometry + an X11 override-redirect window; native X11 or a reachable XWayland display; explicit reason otherwise |
| Voice pack install/update | yes | repository HTTPS and local import |
| Pack generator | yes | folder, zip and audio tooling are platform-neutral |

The authoritative capability contract is the generated TypeScript type for
`get_platform_capabilities`:

```ts
type PlatformCapabilities = {
  hooks_supported: boolean;
  portal_capture_supported: boolean;
  capture_devices_supported: boolean;
  audio_ducking_supported: boolean;
  external_overlay_supported: boolean;
  external_overlay_reason: string | null;
};
```

`platform_capabilities()` returns static implementation support. A missing
portal service, a cancelled picker or a dead PipeWire stream is an **operational
error from the portal command**, never a silent capability downgrade.

## Shortcuts and overlay matrix

| Session | Global shortcuts | External overlay | Code path |
|---|---|---|---|
| X11 native | native `global-hotkey` key grabs | X11 egui window over a monitor portal source when a compositor is running | `gr-os-linux::session::shortcut_transport`, `gr-os-linux::shortcuts`, `gr-overlay-external::window` |
| Wayland native | XDG `GlobalShortcuts` portal | X11 override-redirect egui window on XWayland when `DISPLAY` is reachable; otherwise `external_overlay_reason` names the missing X display | `shortcuts/worker.rs`, `session::overlay_transport`, `gr-overlay-external` forced X11 backend |
| Flatpak on X11 | native X11 key grabs | same as X11 native | `--socket=x11`; `--socket=wayland` is also present, but X11 is the session backend |
| Flatpak on Wayland | XDG `GlobalShortcuts` portal | same XWayland overlay path; the manifest grants `--socket=x11` so the sandbox can reach XWayland. If the host has no XWayland server, the capability is false with a precise reason | `portal/` + `shortcuts/`; `--socket=x11` + `--socket=wayland` |

`DISPLAY` alone never selects X11: `WAYLAND_DISPLAY` or
`XDG_SESSION_TYPE=wayland` wins. That is what prevents an XWayland key grab from
being advertised as a working global shortcut. A Wayland compositor that only
implements ScreenCast but not GlobalShortcuts produces an `unsupported`
shortcut status with the missing-interface reason.

The overlay transport is **not** the shortcut transport. On Wayland the
shortcuts go through the portal, while the overlay deliberately uses XWayland.
The capability check performs a real `x11rb::connect`, not a `DISPLAY` string
check; `fallback-x11` is not enough in the Flatpak because Flatpak withholds it
whenever Wayland is available. The shipped manifest therefore grants
`--socket=x11` explicitly (`fallback-x11` is removed). That is a broader grant
than a portal permission — an X11 client can see other X11 clients — and is a
deliberate tradeoff to make the overlay work on GNOME/KDE Wayland. The main
window still prefers Wayland; only the overlay is forced onto the X11 backend.

## Main window during a session

`destroy_window_on_session_start` hides the main window on Linux instead of
destroying it (the setting name and UI copy are unchanged). Tauri keeps the
shared WebKit `WebContext` alive for the app lifetime because WebKitGTK does not
close its network process when the last webview goes away. Destroying the only
webview therefore leaves its `WebKitWebProcess` resident for as long as the app
runs; recreating the window then adds a second process. The Linux path parks the
page on `about:blank` and hides the window, so the DOM/JS memory is released
while the single WebKit process is kept. Session stop or the tray's
"Pokaż okno" reloads the saved route in that same process. Other platforms
retain the destroy/recreate lifecycle, where the native webview runtime releases
the process with the window.

Dismiss, show, show_at, toggle, destroy and recreate share one transition
owner. A complete transition holds the state lock across its non-blocking Tauri
setters, while the blocking URL/visibility getters and `WebviewWindowBuilder`
creation happen outside it; a main-thread callback therefore cannot deadlock
against a worker that is waiting for the main thread. The saved route is
authoritative and is not cleared when a restore navigation is merely accepted:
a still-blank or not-yet-updated page cannot drop it, a failed restore keeps it
for retry, and a newer explicit route replaces it — including when the newer
route is a live SPA navigation request whose page move has not happened yet.
Window creation reconciles with the newest intent when it completes, so a
dismiss or navigation that lands during a rebuild is not lost.

Routes have separate representations: the SPA event and the frontend `goto`
receive a root-relative route (`/settings/system?tab=audio`), while
`Window::navigate` uses the canonical app URL and `WebviewWindowBuilder` gets
the relative `WebviewUrl::App` path. Resolution always uses the stable app
origin, never the currently observed nested page, so `/session` from
`/settings/system` cannot become `/settings/system/session` and a query is
preserved. Tauri exposes navigation request acceptance, not SPA completion, so
the root layout reports every completed `afterNavigate` route through
`main_window_route_reached`. A report carrying the emitted request id clears
the pending target even after a redirect; once nothing is pending, a user's
ordinary navigation becomes the restore route. A report that arrives while the
target is still pending and does not match it is an older page observation and
cannot steal the accepted intent. The regression tests combine the real Tauri
`MockRuntime` window (single window/webview reuse) with a barrier-controlled
host seam for the dismiss/show, failed-restore, pending-navigation,
completed-route-then-user-navigation and destroy/recreate interleavings; live
WebKit load timing itself remains a desktop check.

On Linux the app also selects WebKitGTK's shared-memory buffer path:
`main` sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` before Tauri starts unless the
variable is already present. The DMA-BUF renderer maps compositor/GPU buffers
into every web process, and those mappings stay resident while the window is
parked on `about:blank` for an OCR session. A matched Wayland Flatpak run
measured the page-less web process at **120 MiB PSS instead of 162 MiB**, and
the hidden-OCR process tree at **477 MiB instead of 532 MiB**. This changes only
the buffer path; it does not alter the sandbox, process lifetime, site isolation
or any security setting. An explicit `WEBKIT_DISABLE_DMABUF_RENDERER=0` (or any
other value) is left for WebKit to interpret, so a user can opt back into
GPU-backed rendering when they prefer it.

## Session teardown

`stop_session` (and the tray/Home paths through the same teardown) drops the
MNN detector/recognizer engines and the voice-pack cache, trims the native
heap, and the stop command then calls `mi_collect(true)`. MNN's tensor arenas
are C++/glibc allocations, not mimalloc ones, so `mi_collect` alone leaves
their freed pages resident. The teardown calls `malloc_trim(0)` on
Linux/glibc; other targets compile that step to a no-op.

A controlled same-process 1280x720 synthetic OCR lifecycle (30 s active, 60 s
after Stop, three alternating pairs that differed only in the post-stop trim)
measured **18.5 MiB lower PSS 5 s after Stop and 19.0 MiB lower at 60 s**
(64.5 -> 46.0 MiB and 72.9 -> 54.0 MiB, means). The active peak (147.3 MiB
PSS) and the one-time model-load heap were identical. The trim itself took
3 ms; the engine-drop teardown took 17.3 ms with it and 15.3 ms without it.
Reloading the engines after the 60 s tail and running a fresh 5 s OCR pass
emitted the expected caption in every run (load 70-99 ms), so the stopped
state restarts.

The paired runs force the engine drop onto a different thread than the one
that grew the arenas, as the app does when inference workers allocate and the
stop command frees. glibc only returns a thread arena automatically when the
owning thread frees it, which is exactly why the trim is needed. A Linux-only
regression in `crates/gr-tauri/src/commands/session/native_heap_release.rs`
drives the real `release_session_resources` with that arena shape and fails
without the trim (63.8 MiB returned with it, 0.0 MiB without). The probe that
produced the paired figures is an evidence artifact, not a shipped example.

## Portal source lifecycle

1. The frontend calls `select_portal_capture_target`. This opens the system
   ScreenCast picker (`SelectSources` with monitor/window/virtual sources,
   `multiple=false`, cursor hidden, no persistence token) and waits for the
   user's choice.
2. On success the backend opens the portal PipeWire remote, starts a dedicated
   PipeWire consumer thread, waits for the first negotiated frame (8 s), and
   returns an opaque `CaptureTarget::Portal { id, name }`.
3. `get_capture_target_info`, dev preview, ROI capture and `start_session` all
   resolve that same handle to the newest frame. The user is not prompted again.
4. Selecting another source closes the previous portal session first.
   `close_portal_capture_target(id)` releases an **idle** selection explicitly;
   closing an already closed selection is a no-op, and a different live handle
   is rejected. Both commands run inside the same native transition as session
   start and stop: they wait for an in-progress start or teardown, re-check the
   live session after acquiring the transition, and hold it across the system
   picker or close. A picker admitted while idle therefore cannot later replace a
   stream that an accepted start consumed, and an idle close cannot race provider
   shutdown. While the system picker is open no session start/stop can run; a
   cancelled picker releases the transition normally.
5. `start_session` consumes the exact handle. Native `PortalSessionLifecycle`
   holds a generation-checked lease for the whole start transition. Common
   teardown — the stop command, tray "Zatrzymaj sesję" and the Home shortcut —
   stops the subtitle provider first and then releases that exact handle. A
   failed start rolls the lease back. The session admission stays set until
   provider shutdown and the exact release have finished, so picker/idle-close
   requests queue for the whole shutdown window instead of slipping into the
   empty `SharedSession` slot. This is independent of the webview: with
   `destroy_window_on_session_start`, or after the main window is removed
   manually (hidden on Linux, destroyed on other platforms), stopping still
   releases the compositor session and PipeWire stream.
   A stale stop/rollback skips a lease that a newer accepted start already
   replaced, so it can never close the newer session's capture. Idle preview/ROI
   sources are not touched by session teardown.
   The backend emits `portal-capture-released { id, error }` after the release
   attempt; `error` is a bounded compositor-close failure but the handle is
   invalid either way. A live page must clear only that exact ID and require a
   fresh selection.
6. A revoked/stopped stream reports a descriptive error. The frame slot is
   replaced, never queued, so memory is bounded to one converted RGBA frame, at
   most one recycled frame buffer and the current PipeWire buffers. Unsupported
   pixel formats are rejected with an error rather than producing a zero-size
   image.

The portal session uses `PersistMode::DoNot`; every selection is an explicit user
action. Restore tokens are intentionally not stored.

### Implemented pixel paths

Packed RGBA/RGBx/BGRx/BGRA/RGB/BGR and YUY2 are converted row-by-row with the
producer's stride. The conversion is unit-tested with padded rows, channel
swizzles, odd YUY2 widths, short buffers and absurd dimensions. Planar formats
(I420/NV12) are not negotiated; the adapter rejects rather than mis-decodes
them.

### HDR desktops

The stream negotiates only the 8-bit formats above, never 10-bit or FP16, so
with HDR enabled in KWin or Mutter the compositor converts the screencast to
SDR before GameReader sees it; GameReader has no Linux tone mapper and needs
none (on Windows the capture crate tone-maps FP16 itself). The compositor's
mapping can be a little brighter or darker than Windows', so per-line preset
rules (`line_appearance`, speaker colours) measure ink against each line's own
background and use colour tolerances wide enough for that shift. The negotiated
format and its colorimetry (raw `spa_video_*` transfer, primaries, matrix,
range) are logged at debug level as `portal stream format negotiated`.

### Known limitations

- The portal does not expose a stable source name; the label is
  `Monitor`/`Okno`/`Źródło wirtualne` plus the negotiated pixel size.
- Window-region geometry on Wayland is not exposed to the app. ROI coordinates
  are relative to the selected source frame, exactly as on Windows.
- The portal may deliver frames only when content changes. The adapter keeps the
  newest frame; OCR cadence is independent of compositor frame delivery.
- Global shortcuts select their transport from the session type, never from
  `DISPLAY` alone: Wayland always uses the portal even when XWayland exports a
  `DISPLAY`. On a Wayland session whose portal does not implement
  `org.freedesktop.portal.GlobalShortcuts` (for example older GNOME), the
  status is `unsupported` with that reason and the native X11 path is **not**
  used as a false fallback.
- Native X11 grabs are held only while a session runs, so an idle GameReader
  takes no keys from other programs. A portal capture source does not say which
  window is in front, so during a session they work in every window. Portal
  bindings stay registered for the app's lifetime, because replacing them can
  prompt the user.
- The portal owns its own approval/configuration dialog. `BindShortcuts` can
  only be called once per portal session, so changing the shortcut settings
  closes the old session and creates a fresh one. A dismissed/cancelled dialog
  is a `failed` status, not a silent no-op.
- The external overlay is an X11 override-redirect window on native X11 and on
  Wayland through XWayland. It is only placeable over a **monitor** portal
  source: the ScreenCast portal documents `position` as monitor-only, and a
  window or virtual source returns a precise "choose a monitor source" geometry
  error instead of a guessed placement. Native X11 also needs a compositing
  manager for per-pixel transparency; `external_overlay_reason` says so when it
  is missing.
- The overlay does not use `zwlr_layer_shell_v1` yet. Mutter (GNOME 50) does not
  expose that protocol, and a layer surface would still need portal geometry
  matched to a `wl_output`. XWayland is the implemented path and is what Mutter
  composites above native Wayland toplevels; a future layer-shell adapter would
  remove the X11 permission requirement on compositors that support it, but is
  not required for the shipped path. If a compositor provides neither XWayland
  nor a future layer-shell adapter, the overlay stays off with an actionable
  reason.
- Portal `Start` geometry is in **compositor coordinates**, not X11 physical
  pixels. Before the presenter receives a rectangle, `overlay_geometry` matches
  it against the live RandR monitor layout:
  - an exact monitor rectangle is accepted (scale 1, including negative or
    non-zero origins);
  - a single-monitor integer scale (2×–4×) is accepted because there is only
    one output the source can be;
  - mixed-scale, fractional-scale and union-desktop rectangles are refused
    with an operational reason instead of a guessed placement.
  The layout is queried on every geometry tick, so unplugging a monitor or
  changing the scale invalidates the retained Start rectangle. Window/virtual
  sources remain unsupported for placement; choose a monitor source.
- A compositor can direct-scan an exclusive-fullscreen surface beneath an
  override-redirect window; windowed/borderless desktop gaming is the supported
  target. This must be re-checked on a real compositor with a live game.
- Audio ducking is a no-op; the UI must not offer it.
- MNN is built with AVX2 but not AVX512 on Linux. MNN 3.6.1's AVX512 int8
  kernels misdecode Polish diacritics on AMD Zen 4 with GCC 15 (the GTA3DE
  smoke frame reads `limuzyne` instead of `limuzynę`). The defect was observed
  on 3.6.1, so the default stays AVX2 until 3.6.2's int8 path is re-checked.
  `GR_MNN_AVX512=1` opts in for a benchmark/diagnostic build only.
- MNN compiles in strict C++11 mode on Linux (`CMAKE_CXX_EXTENSIONS=OFF` in
  `crates/gr-ocr-mnn/build.rs`). CXX extensions are on by default, so CMake
  previously appended `-std=gnu++11` after MNN's own `-std=c++11` and
  `-D__STRICT_ANSI__`; GCC 16 (the GNOME 51 Flatpak SDK) predefines
  `__GLIBCXX_TYPE_INT_N_0=__int128` in GNU mode, while libstdc++ 16 defines
  `std::abs(__int128)` for strict mode, producing a redefinition in
  `<bits/std_abs.h>`. Keep the dialect and the manual macro consistent.

## Backend contract for the frontend

- `get_platform_capabilities()` — cached once by the frontend; unknown/failed
  loads must not enable unsupported actions, and every gated surface offers a
  retry.
- `select_portal_capture_target()` — opens the user picker and returns an opaque
  `CaptureTarget` with `kind: "portal"`. Show cancellation/revocation as normal
  errors and allow retry.
- `close_portal_capture_target(id)` — release an idle source. Like the picker,
  it is serialized with session start/stop and rejected while a session is live
  or being torn down.
- `portal-capture-released { id, error }` — emitted by native teardown or startup
  rollback after the consumed handle has left the registry. Clear that exact
  target (the error is advisory); a different/newer ID is untouched. The store
  retains every released ID for the app run, so a burst of terminal outcomes
  cannot hide an older handle that setup is still showing.
- `start_session` on Linux requires a portal target and `source: "ocr"`. A hook
  request or a direct monitor/window/device target is rejected before any side
  effect.
- `get_shortcut_status()` returns the generated `ShortcutStatus` shape:
  `{ backend: "native" | "portal" | "unsupported", state: "pending" | "active" |
  "partial" | "failed" | "unsupported", reason, bindings: [{ action,
  accelerator, state: "pending" | "registered" | "failed" | "unsupported",
  active_trigger, reason }] }`. `shortcuts-status-changed` emits the same
  complete snapshot. `retry_shortcut_registration()` re-reads the persisted
  bindings and starts a fresh attempt after a portal disconnect, dismissal or
  startup collision. `active_trigger` is the portal's user-facing trigger
  description and may differ from the requested accelerator after the user
  edits it in the system dialog.
- `toggle_overlay()` returns the precise geometry/unavailability error when the
  active session has no usable overlay. On Linux the capability is true for
  native X11 and for Wayland with a reachable XWayland display; on a Wayland
  sandbox without the X11 socket it is false and `external_overlay_reason`
  names the missing display/socket. Do not infer overlay support from `DISPLAY`
  or the window backend in the frontend; use the capability report.
- `get_overlay_status()` returns the retained `OverlayOperationalStatus`:
  `{ state: "idle" | "visible" | "unavailable" | "failed", reason, recovery:
  "retry" | "select_monitor_source" | null }`. `overlay-status-changed` emits
  the same complete snapshot on every transition. The status is updated by the
  shortcut path (`Alt+D`), `toggle_overlay`, the presenter's asynchronous
  render/context failures and session start/stop, so a failed action is
  never only a log line. A newly shown or recreated main window must call
  `get_overlay_status()` to recover a failure that happened while the webview
  was not running (it is hidden on Linux during a session, destroyed on other
  platforms).
  - `failed` with `recovery: "retry"` — presenter/window/GL failure; offer the
    ordinary overlay toggle again. An asynchronous render/context/swap failure
    clears the controller's visible state and retires the broken renderer, so
    the first toggle after the failure is a real retry: it starts a new
    lifecycle generation, recreates the window, and publishes `visible` only
    after the show is acknowledged. A late failure from a retired generation
    cannot replace the new state.
  - `failed` with `recovery: "select_monitor_source"` — window/virtual source,
    stale portal handle, or an unprovable scaled/mixed layout; open the portal
    picker and choose a **monitor** source.
  - `unavailable` — the session capability itself is false; render the
    `reason` and do not offer an overlay action.
  A normal session stop publishes `idle`; the frontend does not keep a stale
  failure once the overlay has no session target. Retained failures are read
  from the snapshot whenever a recreated main window mounts during the session.
  Session start/stop, OCR/audio and portal teardown must continue when the
  overlay reports a failure; the overlay is not a prerequisite for a running
  session.
- `list_windows`/`list_monitors`/`list_capture_devices` return empty lists on
  Linux; use the portal picker instead.
- `capture_target_thumbnails` supports a selected portal target; other targets
  return per-target errors.

## Frontend behaviour (implemented)

The capability report is consumed through
`src/lib/stores/platform.svelte.ts`. Every flag is false until a successful
report, so loading and failure never enable a runtime action; the shared
`platform-capability-notice.svelte` shows the pending/error state and a retry
button. Session, library, settings, the pack HOOK page and onboarding all use the
same store; no frontend code inspects the operating system.

- **Session page.** With `portal_capture_supported`, the target step renders
  `portal-source-picker.svelte` instead of the Windows window/monitor/card
  dialog. It calls `select_portal_capture_target`, keeps the opaque target
  unchanged for `start_session`, and loads geometry (`get_capture_target_info`)
  plus a preview (`capture_target_thumbnails`). The backend releases the previous
  portal session before it opens a new picker, so the UI clears the old target at
  the start of every reselection — a cancelled picker leaves no stale handle.
  Cancellation and errors show a retry action; preview failure is non-blocking.
  A generation counter discards late geometry/preview results from a replaced
  source. Portal ownership is explicit: a picker destroyed while the system
  dialog is open closes a late returned handle instead of publishing it, and the
  session page closes an idle selected target when setup is left. A pending
  `start_session` or active session is owned natively; its consumed handle is
  released by stop or startup rollback even while the main window is hidden or
  destroyed. An accepted start immediately drops the setup copy, because native
  ownership
  makes that handle unstartable. The `portal-capture-released` event records the
  exact consumed ID; the page clears only a matching target, disables Start for
  it immediately, and requires a fresh selection. Releasing earlier handles in
  the same burst remains visible to the page, while a newer selected ID is never
  cleared. The same rules apply to a setup remounted after a tray/Home stop, and
  a failed start after setup was left closes the idle handle only when no native
  release was reported, avoiding duplicate close ownership. Cleanup failures
  surface as a toast with the reselect step; close is best-effort and ID-specific,
  so late cleanup cannot tear down a newer selection and a rejected close never
  becomes an unhandled rejection.
  The setup and active monitor also render `overlay-runtime-notice.svelte`, fed
  by `get_overlay_status` and `overlay-status-changed`. The retained snapshot is
  loaded on every session-page mount, so a window shown by the tray (or one
  mounted after a failure that happened while the main window was not visible)
  shows the current operational reason. `failed` + `retry` invokes the real `toggle_overlay`
  command. `failed` + `select_monitor_source` is an explicit action: it stops
  the session only after the click, then requests the portal picker for a
  monitor source. `unavailable` renders the reason and offers no overlay action.
  None of these states prevents OCR/audio from continuing or changes saved
  overlay settings.
- **Packs.** A dual-mode pack keeps OCR and states that HOOK is unavailable when
  `hooks_supported` is false. A HOOK-only pack cannot start; the page and the
  library detail panel explain why. Navigation state or a rehydrated session
  asking for HOOK falls back to OCR for dual-mode packs and remains blocked for
  HOOK-only packs. Hook plugins and saved hook overrides are never deleted.
- **Library.** The installed-pack actions require a loaded capability report.
  Without hook support the HOOK button is replaced by a Polish explanation while
  OCR, settings, install/update and removal remain available.
- **Settings.** Audio ducking is disabled with a concrete explanation and the
  mute slider is hidden when `audio_ducking_supported` is false; the saved value
  is retained. The `Nakładka` section is hidden from the settings nav when
  `external_overlay_supported` is false; its direct route translates the
  backend's `external_overlay_reason` into Polish, disables every control while
  keeping the saved values visible, and offers a capability refresh. When the
  overlay is available through the capture portal, the page states that placement
  requires a monitor source; window and virtual sources are rejected by the
  backend with a precise geometry error. On X11 with a compositor the same
  capability enables the controls. The pack `HOOK` section is hidden on no-hook
  platforms; direct navigation explains the runtime limitation and disables
  editing while keeping the saved strategy. Shortcut settings stay editable on
  every Linux session because the portal lets the user choose the actual
  trigger; `/settings/shortcuts` reads `get_shortcut_status` and
  `shortcuts-status-changed` to show pending, partial, failed and unsupported
  registration, per-action reasons, and the real retry command. A portal-reported
  `active_trigger` that provably differs from the saved accelerator is stated
  explicitly; a localized or unrecognized description is shown with both values
  and an explicit "cannot prove equivalence" note instead of asserting that the
  configured key was rejected. Saved bindings are never erased by a pending or
  failed read, and a listener failure is presented as a recoverable observation
  error whose retry re-subscribes before loading a fresh snapshot. The session
  setup page shows a non-blocking overlay-unavailable note with the same backend
  reason and a link to the overlay settings.
- **Tests.** `bun run check` and `bun run test:coverage` cover Linux and Windows
  reports, unknown/error/retry, portal cancellation/retry/reselection and stale
  responses, late-handle release and idle teardown ownership (pending/active
  start retention), native stop/failed-start invalidation of the consumed target,
  accepted-start setup relinquish and stop-to-fresh-selection, setup remount after
  a stop, release bursts and old/new-handle races, duplicate-close avoidance,
  HOOK-only/dual-mode packs, persisted HOOK navigation, library start actions,
  ducking, the translated overlay reason and capability retry, the
  monitor-source note, and the settings nav. Shortcut-status tests cover the
  backend snapshot/event store, pending/active/partial/failed/unsupported copy,
  rejected and unprovable portal triggers, listener failure recovery, read
  failures that keep saved bindings, retry command failures and unchanged Windows
  behavior. Overlay-status tests cover the retained operational snapshot, stale
  response fencing, listener recovery, the real toggle retry, live status events,
  explicit monitor-source recovery and the unavailable path without an overlay
  action. Native tests in `gr-tauri` drive
  the production lifecycle seam with a fake platform and barrier-controlled
  provider stop: picker/idle close queue for provider shutdown and the exact
  release, a queued selection cannot replace an accepted start, picker and close
  hold the transition across their platform operation, failed-start rollback
  performs one exact-ID release and terminal event, stale leases leave a newer
  handle alive, and direct-target stops never touch the portal registry. The
  capture-target command bodies are tested through the same seam with an empty
  session slot while an admission is live. `gr-os-linux` tests the exact-selection
  registry decision that protects a newer source. Native portal capture
  and the real Tauri window still need a graphical Linux session — this workspace
  has no `flatpak`, portal service or compositor, so those checks remain manual:
  `flatpak run pl.gamereader.GameReader`, open `Sesja`, cancel and reselect a
  source, start OCR, then inspect `/settings/sound`, `/settings/overlay` and a
  dual-mode pack's `/library/<id>/settings`.

## Building on Linux

### Toolchain and native dependencies

The repository pins Rust 1.98.0 in `rust-toolchain.toml`. The Linux build also
needs:

- GTK/WebKitGTK 4.1, libsoup 3, JavaScriptCoreGTK 4.1 (Tauri).
- ALSA headers (rodio/cpal).
- PipeWire and SPA development headers (`libpipewire-0.3`, `libspa-0.2`).
- CMake, Ninja, a C/C++ toolchain and Clang/libclang (MNN, libopus and bindgen).
- Node/npm for the frontend build (the Flatpak uses the Node 22 SDK extension;
  the repository's normal developer workflow still uses Bun).

Ubuntu 24.04:

```sh
sudo apt-get install build-essential clang cmake libasound2-dev libclang-dev \
  libgtk-3-dev libjavascriptcoregtk-4.1-dev libpipewire-0.3-dev \
  libspa-0.2-dev libsoup-3.0-dev libwebkit2gtk-4.1-dev libwayland-dev \
  libxkbcommon-dev ninja-build pkg-config
```

Windows hook crates (`gr-hook-runtime-*`, `gr-hook-injector-*`,
`gr-hook-plugins-*`, `xtask`) are Windows-only and must be excluded from Linux
workspace checks. `gr-hook`, `gr-hook-abi` and `gr-hook-ipc` compile to their
cross-platform stubs so the composition root can stay uniform.

### Native development build

```sh
git submodule update --init --recursive
bun install
bun run build
cargo build -p gr-tauri
```

`crates/gr-tauri/tauri.linux.conf.json` overrides the build command to
`npm run build` and disables Tauri bundling; the Linux shipment is produced by
Flatpak, not by Tauri's NSIS/MSI targets. `crates/gr-tauri/tauri.windows.conf.json`
adds the hook runtime resources back only on Windows.

The app needs a desktop session with a running `xdg-desktop-portal` frontend
(GNOME/KDE/wlroots implement the ScreenCast interface).

### Flatpak

The manifest is `flatpak/pl.gamereader.GameReader.yml`. It uses
`org.gnome.Platform//51` / `org.gnome.Sdk//51` and the matching
`org.freedesktop.Sdk.Extension.rust-stable`, `node22` and `llvm22` extensions
(branch `26.08`).

Offline sources are checked in:

- `flatpak/cargo-sources.json` — every registry crate from `Cargo.lock`, plus a
  vendored `cargo/config`.
- `flatpak/node-sources.json` — the npm cache for `package-lock.json`.
- `package-lock.json` is kept in sync for the Flatpak/Node build; Bun remains the
  normal developer package manager.

Regenerate after dependency changes with the generators pinned to
[flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools) commit
`9d86d336a39b9af38b86f114b6ce5820fe260f91` (2026-10-25), Python 3.11+:

```sh
# npm lock (only when package.json changes). Generate it in a scratch directory
# without node_modules: npm preserves entries from an existing tree without
# resolved/integrity, and flatpak-node-generator cannot turn those into cache
# sources (zimmerframe). Review any version changes against bun.lock
# before committing; a packaging repair must not silently upgrade the build.
mkdir /tmp/gamereader-lock && cp package.json /tmp/gamereader-lock/
(cd /tmp/gamereader-lock && npm install --package-lock-only --ignore-scripts)
cp /tmp/gamereader-lock/package-lock.json package-lock.json

# If a lock refresh happened in place against Bun's node_modules and entries
# lost resolved/integrity, repair them from the registry at the exact locked
# versions (no version or graph changes):
python3 bin/sync-package-lock.py

# cargo sources
python3 flatpak-builder-tools/cargo/flatpak-cargo-generator.py \
  Cargo.lock -o flatpak/cargo-sources.json

# node sources
flatpak-node-generator npm package-lock.json -o flatpak/node-sources.json \
  --node-sdk-extension org.freedesktop.Sdk.Extension.node22//26.08

# Verify both manifests cover every lockfile package. The Flatpak build
# workflow runs this before its bundle step, so a missing regeneration fails
# in seconds instead of after the runtime install.
python3 bin/check-flatpak-sources.py

# Verify the native Cargo cache cannot restore MNN/libopus objects from a
# different submodule or build-input identity. The Flatpak build workflow runs
# this before its cache restore, so it also guards the on-demand bundle.
python3 bin/check-flatpak-cache.py
```

`flatpak-node-generator` comes from the `node/` directory of that commit:

```sh
pipx install "git+https://github.com/flatpak/flatpak-builder-tools.git@9d86d336a39b9af38b86f114b6ce5820fe260f91#subdirectory=node"
```

`flatpak-cargo-generator.py` is the `cargo/` script from a checkout of the same
commit. The check rejects npm lockfile entries without `resolved`/`integrity`,
so the Bun-populated-`node_modules` mistake cannot silently ship again.

Build and install locally. This needs flatpak-builder 1.4.4 or newer: older
releases are untested (Ubuntu 24.04 ships 1.4.2; use Ubuntu 26.04,
`ppa:flatpak/stable` or `org.flatpak.Builder`).
`flatpak-builder` runs `patch`, `eu-strip` and `eu-elfcompress` on the host,
so install it with its recommended packages (on Debian/Ubuntu:
`apt-get install flatpak-builder` without `--no-install-recommends`, or add
`patch elfutils` explicitly):

```sh
flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y flathub \
  org.gnome.Platform//51 org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08 \
  org.freedesktop.Sdk.Extension.node22//26.08 \
  org.freedesktop.Sdk.Extension.llvm22//26.08

# Host directory for the release `target/` tree. The manifest bind-mounts it
# into the sandbox; a missing path fails the build, so always create it first.
mkdir -p /tmp/gamereader-flatpak-cargo-target

flatpak-builder --user --force-clean --disable-rofiles-fuse \
  --state-dir=/tmp/gamereader-flatpak-state \
  --repo=/tmp/gamereader-flatpak-repo \
  /tmp/gamereader-flatpak-build \
  flatpak/pl.gamereader.GameReader.yml

flatpak build-bundle /tmp/gamereader-flatpak-repo GameReader.flatpak pl.gamereader.GameReader
flatpak install --user -y GameReader.flatpak
flatpak run pl.gamereader.GameReader
```

The manifest's application module uses a `type: dir` source for local builds.
Keep the builder state/build/repo directories outside the checkout (as above) so
the source copy does not include them, and prefer a clean clone/worktree without
`target/` or `node_modules/`. Flathub submission should replace the `dir` source
with a pinned git source; the offline source lists stay the same.

### Flatpak document-portal launch failure

If `flatpak run pl.gamereader.GameReader` prints:

```text
bwrap: Can't find source path /run/user/1000/doc/by-app/pl.gamereader.GameReader: No such file or directory
```

the sandbox never started; this is not an application error and the finish-args
are not the cause. Flatpak adds a bind mount for the per-app document-portal
view (`$XDG_RUNTIME_DIR/doc/by-app/$APP_ID`) to every sandbox. This manifest
grants no filesystem access at all — `flatpak info --show-permissions` should
show only the sockets, devices and D-Bus names listed above — so there is no
`--filesystem` argument to add or remove. The source path is a FUSE mount owned
by the host's `xdg-document-portal`; when that mount is absent, empty or stale,
bwrap fails before `GameReader` is executed.

Diagnose the host condition:

```sh
mountpoint /run/user/1000/doc
ls -ld /run/user/1000/doc/by-app/pl.gamereader.GameReader
systemctl --user status xdg-document-portal.service
journalctl --user -u xdg-document-portal.service -n 50 --no-pager
```

Safe recovery (restart only the user portal; no filesystem permission change):

```sh
systemctl --user restart xdg-document-portal.service
# Verify the FUSE mount and the per-app directory; then retry the app.
mountpoint /run/user/1000/doc
flatpak run pl.gamereader.GameReader
```

If the restart does not restore it, log out and back in (or restart the
session). A second portal instance started by `dbus-run-session`, a GNOME
devkit session or a root-owned desktop process can replace the FUSE mount and
then remove it on exit; exit that session and keep one user portal. Do not
`chmod`/`chown` `/run/user/1000/doc` or delete the per-app directory — it is a
read-only FUSE projection, and the next launch recreates the app view only when
the portal mount is healthy. See xdg-desktop-portal issues
[#318](https://github.com/flatpak/xdg-desktop-portal/issues/318) and
[#2140](https://github.com/flatpak/xdg-desktop-portal/issues/2140), and Flatpak
issue [#1359](https://github.com/flatpak/flatpak/issues/1359).

The test desktop used for this branch had `/run/user/1000/doc` mounted and the
per-app directory present; `flatpak run --command=sh pl.gamereader.GameReader -c
true` succeeded, so the missing-mount state could not be recreated without
stopping the host portal. The recovery above is the upstream-documented action
for that host state, not a claim that the manifest was changed.

`type: dir` sources are never cached by flatpak-builder, so every run re-executes
the module's build commands. The one output worth keeping across runs is the
release `target/` tree, so the manifest sets `CARGO_TARGET_DIR` outside the
source copy and bind-mounts it from
`/tmp/gamereader-flatpak-cargo-target`:

```yaml
build-options:
  build-args:
    - --bind-mount=/run/build/cargo-target=/tmp/gamereader-flatpak-cargo-target
  env:
    CARGO_TARGET_DIR: /run/build/cargo-target
```

`--force-clean` only erases the output directory, so the bind-mounted tree
survives and `cargo` reuses every dependency artifact whose fingerprint still
matches. Delete the directory for a reproducible from-scratch build.

Manual builds and PR rehearsals cache that tree with an exact key over
`Cargo.lock`, `Cargo.toml`, `.cargo/config.toml`, `rust-toolchain.toml`,
`package-lock.json`, the manifest, every `build.rs`, the MNN C++ shim, the
release LTO mode and the three submodule revisions; the source SHA is
deliberately not part of the key, so one entry serves every commit that keeps
the dependency graph. There is no `restore-keys` fallback: a changed submodule
revision or build input is a cold build rather than a restore from a different
native identity. The manifest normalizes only `cargo/vendor` mtimes;
`modules/MNN` and `modules/libopus` keep their checkout/update mtimes so Cargo's
`rerun-if-changed` and CMake see changed native sources as newer than a restored
object. A fresh checkout therefore rebuilds the native libraries, while a local
incremental run still reuses unchanged objects through CMake's own dependency
check. `bin/check-flatpak-cache.py` enforces the exact-key/no-fallback rule and
runs the manifest's normalization command against a small fixture. The
workflow's `Check the Flatpak Cargo cache mount` step fails if it and the
manifest disagree about the host path.

The Flatpak build sandbox has none of the `/etc/debian_version`,
`/etc/alpine-release` or `/etc/arch-release` markers CMake's `GNUInstallDirs`
checks, so on 64-bit Linux it defaults the install libdir to `lib64`.
`crates/gr-opus/build.rs` pins `CMAKE_INSTALL_LIBDIR=lib` because its link path is
`<prefix>/lib`; without that libopus installed the archive where rustc never
looked and the bundle failed to link it.

The manifest's cargo command pins `-j 1`, `profile.release.lto="thin"` and
`profile.release.codegen-units=16`. A private-repo GitHub runner has only ~8 GB
RAM; the sampled build reached 7.8 GB used / 148 MB available and was signalled
with SIGTERM mid-compile, with no compiler error. The largest native/OCR
codegen units are what approach that ceiling with the repository's default
`codegen-units = 1`, so the Flatpak build splits them into 16 units and uses
thin LTO for the final link. The workflow's bundle step samples `free -m`/`df -h`
every 15 seconds into the job log so a future resource failure is visible.

`-j 1` is the shipped configuration, not a build knob. The manifest still reads
`GR_CARGO_JOBS` / `GR_CARGO_LTO` from the host through
`build-options.secret-env`, because the Flatpak build workflow needs a
reproducible way to select the link mode for its packaging validation; unset,
the inline `-j 1` / `thin` defaults apply, so a local `flatpak-builder` run and
a Flathub build always produce the shipped artifact.

Thin LTO is what ships — measured at 20m08s of a 21m32s warm release build. The
manual Flatpak build sets `GR_CARGO_LTO=false`: an on-demand
bundle is a packaging check (offline sources, manifest, desktop/AppStream
metadata, exported bundle), not a release candidate. The two modes keep
separate `flatpak-cargo-*` cache entries because Cargo's profile hash covers
`lto`.

### Shareable test bundle from Windows (Docker)

A Windows checkout can build the same Flatpak with Docker Desktop. The wrapper
always builds the local working tree: committed files plus uncommitted edits
and untracked, non-ignored files. It snapshots them into a git tree object
(line endings normalized to LF, ignored build output excluded) without touching
the real index, HEAD or the manifest:

```powershell
pwsh -File .\flatpak\docker\build.ps1
# optional: -Lto false, -Jobs 4
```

Prerequisites:

- Docker Desktop running Linux containers.
- Populated native submodules (`modules/MNN`, `modules/libopus`).
- Enough memory in the Docker VM. Below 10 GB the script builds with one Cargo
  job, and the release link (thin LTO) then runs for 20+ minutes without
  output. Raise the WSL limit (`memory=16GB` under `[wsl2]` in
  `%UserProfile%\.wslconfig`) or pass `-Lto false` for a quick test bundle.
- Roughly 30 GB free inside the Docker VM, plus network access on the first run.

The first run downloads `org.gnome.Platform//51`, its SDK and the three SDK
extensions through `flatpak-builder --install-deps-from=flathub` into the
`gamereader-flatpak-system` volume. It also downloads the offline crate/npm
archives into `gamereader-flatpak-work`. Later runs reuse both volumes. The
release Cargo target tree lives in the `gamereader-flatpak-cargo` volume.

The tray is a StatusNotifierItem published over D-Bus by `gr-os-linux`, so the
manifest builds no tray library. It claims no well-known bus name (the sandbox
would refuse it), and needs only `--talk-name=org.kde.StatusNotifierWatcher`.
A desktop with no tray host, such as GNOME without an AppIndicator extension,
shows no icon; the app still runs, and during a session the `Home` shortcut stops
it and reopens the window.
The tray's D-Bus behaviour has an ignored test,
`crates/gr-os-linux/tests/tray_status_notifier.rs`, whose header says how to run
it, including behind the sandbox's bus proxy.

The container runs `--privileged` because `flatpak-builder` uses `bubblewrap`
for its build sandbox. If the daemon still rejects the namespace/mount setup,
run `flatpak/docker/build-flatpak.sh` in an Ubuntu WSL2 distribution or on a
Linux host with the same mounts and `GR_SOURCE_REF` set to the tree object
`build.ps1` prints (`Source: working tree on top of … (tree <id>)`), or try
`--cap-add=SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined`.

Output, ignored by git:

```
target/flatpak/GameReader-<version>-x86_64.flatpak
target/flatpak/GameReader-<version>-x86_64.flatpak.sha256
target/flatpak/INSTALL.txt
```

The bundle is unsigned, x86_64-only and intended for a single tester. The
tester installs it with:

```sh
flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y flathub org.gnome.Platform//51
flatpak install --user -y ./GameReader-<version>-x86_64.flatpak
flatpak run pl.gamereader.GameReader
```

Release the build caches when they are no longer needed:

```sh
docker volume rm gamereader-flatpak-system gamereader-flatpak-work gamereader-flatpak-cargo
```

### Flatpak fails before startup: missing document-portal path

If launching the installed bundle prints:

```text
bwrap: Can't find source path /run/user/1000/doc/by-app/pl.gamereader.GameReader: No such file or directory
```

Flatpak cannot mount the host document portal into its sandbox, so GameReader
has not started. The UID in the path depends on the logged-in user. This can
happen when the document portal is still running but its FUSE mount has gone
away; see the [upstream portal report](https://github.com/flatpak/xdg-desktop-portal/issues/2140).
Rebuilding GameReader or changing its filesystem permissions does not restore
that host mount.

Close apps using portal file pickers or screen sharing first: restarting the
portal can interrupt their sessions. From a terminal in the normal graphical
login session, as the logged-in user (without `sudo`), run:

```sh
systemctl --user restart xdg-document-portal.service
systemctl --user restart xdg-desktop-portal.service
flatpak run pl.gamereader.GameReader
```

If user services are unavailable, log out of the desktop and log back in, then
retry. Do not manually create `/run/user/1000/doc/by-app/...`: the document
portal owns this FUSE filesystem. Run Flatpak on the existing desktop D-Bus
session; a separate `dbus-run-session` sharing the same `XDG_RUNTIME_DIR` can
replace and then unmount the desktop's document portal.

If it still fails, collect the host service status and logs:

```sh
systemctl --user status xdg-document-portal.service xdg-desktop-portal.service
journalctl --user -b -u xdg-document-portal.service -u xdg-desktop-portal.service --no-pager
findmnt -M "$XDG_RUNTIME_DIR/doc"
```

An active service alone does not prove its document mount exists. Ensure the
host has `xdg-desktop-portal` and the desktop's portal backend installed;
GameReader also needs a backend with ScreenCast support for OCR capture.

### Verification status

The backend is compiled and unit-tested on Linux in this workspace. The shortcut
matrix, portal response projection, stale-session filtering, duplicate
activation gate, subscribe-before-bind ordered replay, retry-after-completed
failure/panic, session detection, XWayland reachability, portal compositor→X11
geometry proof, presenter acknowledgement and overlay operational status all
have unit coverage. A real portal session,
Flatpak build and installed-app smoke test still require a desktop session with
`xdg-desktop-portal`, a compositor providing ScreenCast (and, for Wayland
shortcuts, `GlobalShortcuts`), and the Flatpak runtime/SDK installed. The exact
commands are below. The Windows cross-check is unavailable on this Linux host
(`x86_64-pc-windows-msvc` target plus MSVC linker/Windows SDK absent). A
`cargo check --target x86_64-pc-windows-msvc` of `gr-core`, `gr-os`,
`gr-os-windows` and `gr-overlay-external` succeeds, but the full `gr-tauri`
cross-check stops in `aws-lc-sys` because its C build needs an MSVC-compatible
compiler, not because of Rust code in this change.

```sh
# from a graphical session, after installing the bundle
flatpak run pl.gamereader.GameReader
# then select a monitor/window in the system picker and start an OCR session
```

Manual shortcut/overlay checks after the bundle starts:

1. On an X11 session, open `Ustawienia → Skróty`, press a shortcut field, assign
   a new key, then verify `get_shortcut_status` is `active`. Start a session
   and verify the key fires while another window is focused; stop it and verify
   the other window receives the key.
2. On a Wayland session, the same page must show the portal approval dialog.
   Cancel it and verify the status becomes `failed` with the portal reason;
   use the retry action, approve, and verify `active` plus a real key press.
3. On X11 with a compositor, select a **monitor** source, start OCR, toggle the
   overlay and verify it draws above the game with clicks passing through.
   Reselect a window source and press `Alt+D`: `get_overlay_status` must be
   `failed` with `recovery: "select_monitor_source"` and the same reason must
   reach the session UI; the OCR/audio session must keep running. Do the same
   after stopping a session (no managed overlay) and verify `unavailable` with
   a reason rather than a silent shortcut.
4. Change the monitor layout/scale while the portal source stays selected and
   press `Alt+D` again. An unprovable layout must produce a failed status with
   the X11 layout and portal rectangle in the reason; do not accept a guessed
   placement. A single-monitor 2× scale must place correctly.
5. Remove the main window during an OCR session (X button with minimize-to-tray,
   or `destroy_window_on_session_start`), trigger an overlay failure, then show
   the main window through the tray **while the session is still active** and
   verify the session monitor's `overlay-runtime-notice` shows the retained
   reason and recovery action. Clicking `Ponów próbę` for a
   presenter/window failure must invoke the real overlay toggle. Clicking
   `Zatrzymaj sesję i wybierz monitor` for a source/geometry failure must stop
   the session only then, open the portal picker, and let OCR/audio continue
   until that click. After a normal stop, `get_overlay_status()` returns
   `idle` because the overlay no longer has an active session target; that is
   not a retained failure.
6. On Wayland, verify `get_platform_capabilities.external_overlay_supported` is
   true and the overlay appears above a native Wayland window through
   XWayland; clicks outside the overlay must reach the window underneath. Then
   run the Flatpak with no reachable X11 socket (or a compositor without
   XWayland) and verify the flag is false with a non-empty
   `external_overlay_reason` naming the missing X display. Do not infer support
   from `DISPLAY`.
7. Inside the Flatpak sandbox, check the actual grants rather than the host
   environment: `flatpak info --show-permissions pl.gamereader.GameReader`
   must show `sockets=x11;wayland;...` and the overlay must be able to connect.
   `fallback-x11` is not sufficient when Wayland is present.

There is no automated substitute for the user-consent picker. The
Flatpak build workflow builds the Flatpak and
validates the desktop/AppStream metadata; it does not drive the interactive
ScreenCast picker. The interactive smoke test must be run on a desktop and
recorded by the reviewer.

[CI](development.md#ci) runs Linux and Windows quality checks for native and full PRs.
Linux tests `gr-os` and `gr-os-linux` inside a private D-Bus session, including
the tray test. Both package rehearsals and [Release](releasing.md) use thin LTO.
Tagged builds start with a clean Cargo target. Standalone manual builds disable
LTO. Every build installs the exported Flatpak on the runner and checks the
executable, OCR models, sounds and license files before uploading it.

The Linux job runs
sequential lint, docs and test steps over one checkout, toolchain and `target/`
directory: Linux-supported clippy `--all-targets -D warnings`, rustdoc with
`RUSTDOCFLAGS=-D warnings`, one Tests (Linux) coverage contract split into
sequential app (`cargo test -p gr-tauri`), remaining-crates and OCR
(`gr-ocr`, `gr-ocr-engine`, `gr-ocr-mnn` with `mnn`) commands, and the Xvfb
overlay lifecycle regression. Every command passes `--locked`. The former
separate app/crates/OCR jobs each paid for a cold checkout, native-dependency
install and overlapping app/dependency compile; the single job reuses
build-script/native output, proc macros and common dependency artifacts. Clippy,
rustdoc and test linking remain distinct compiler products (check metadata, doc
artifacts and test-profile codegen), so this is not one interchangeable
compile. `bin/check-flatpak-cache.py` now discovers the Flatpak build workflow
and requires exactly one active or parked copy; a tree with both files or
neither is rejected with the expected paths.

Windows quality runs workspace Clippy and tests over a shared target.
It tests the OS facade and adapter separately, including the preview timeouts.
It first stages
`target/hook-resources/hook/` with `cargo run -p xtask --locked -- build-hook`, because
`gr-tauri`'s build script validates the resource path and a bare clippy/test
job fails without it.

`crates/gr-overlay-external/tests/overlay_lifecycle.rs` is the regression for
the winit X11/XIM teardown panic. It is opt-in locally
(`GR_OVERLAY_LIFECYCLE_TEST=1`) because it opens a real X11 window. The
Linux workflow runs it under `xvfb-run` with llvmpipe, so the GLX
surface destruction and `DestroyNotify` input-context teardown execute in the
same order as on XWayland. A mock cannot catch this class of bug.

The Linux job sets `CARGO_PROFILE_DEV_DEBUG=0` /
`CARGO_PROFILE_TEST_DEBUG=0`: the workspace test link otherwise fills the
runner disk and the job dies with `No space left on device` while the test step
is still marked in progress. That failure has no usable test log — treat it as
disk exhaustion, not a timeout.

### Memory measurement

Use `bin/measure-memory.py` for a process-tree comparison. It reads
`/proc/<pid>/smaps_rollup` for every descendant and reports PSS, RSS,
private-dirty, anonymous and per-role totals. PSS is the comparison number:
WebKit helpers and the app share library pages, so summing RSS overstates the
cost.

```sh
# Already-running app (repeat snapshots while you exercise a session):
python3 bin/measure-memory.py --pid <pid> --samples 3 --interval 2 \
  --json /tmp/gamereader-memory.json

# Spawn the Flatpak and measure its tree. The process group is terminated at
# the end; the script waits 3 s for WebKit helpers to appear.
python3 bin/measure-memory.py --spawn --samples 3 --interval 2 -- \
  flatpak run pl.gamereader.GameReader
```

For a controlled before/after, use the same release binary, the same portal
source, the same voice pack/session, and the same elapsed time after the first
frame. Record the app log's `process memory` lines (`mem_diag`) as the Rust-only
cross-check. The idle Flatpak UI measured on the company test desktop — using
the pre-existing installed test bundle, not this PR head — was 290.6 MiB PSS /
428.9 MiB RSS; WebKitWebProcess + WebKitNetworkProcess accounted for 152.4 MiB
PSS (52%). Those numbers cover an idle UI, not an active OCR session, and must
not be presented as the board's 1.0–1.4 GB active-session figure.

The active OCR main-process profile also includes the portal frame pipeline,
not only the MNN arenas. In an isolated 2560x1440 RGBA run with a 24-caption
sequence and the exact base source, reusing one frame buffer instead of copying
each converted frame into a second `Arc<[u8]>` allocation measured 472.9 ->
433.5 MiB PSS at 60 s and 461.0 -> 427.3 MiB at 5 min, with the mimalloc mapping
falling from 168.5 to 123.2 MiB at 60 s. The synthetic producer's PipeWire
buffer pool is a test artifact and is not part of that delta; a real compositor
negotiates its own pool. OCR text set/confidence and CPU were unchanged. See
`crates/gr-os-linux/AGENTS.md` for the invariant.

The Linux main window defaults to WebKitGTK's shared-memory buffer path
(`WEBKIT_DISABLE_DMABUF_RENDERER=1`, see above). When comparing a candidate
against an older bundle, check that both inherited the same value: a bundle
that still uses the DMA-BUF renderer adds roughly 40–50 MiB PSS to the
page-less `WebKitWebProcess` in the hidden-OCR state. A `WEBKIT_DISABLE_DMABUF_RENDERER`
override on either side invalidates the comparison.
