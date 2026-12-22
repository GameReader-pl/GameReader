# AGENTS.md

`gr-overlay-external` is the dedicated-thread **egui** adapter for the overlay
presenter port. It owns the winit event loop, an OpenGL context (via
`glutin` + `glutin-winit`), an `egui::Context`, and an `egui_glow::Painter`.

## Boundaries

- On Linux the presenter is an X11 override-redirect window. Native X11 uses it
  directly; a Wayland session uses XWayland when `gr-os` reports
  `overlay_requires_xwayland()`, which forces winit's X11 backend through
  `EguiOverlayPresenter::new_with_xwayland(true)`. Both `WAYLAND_DISPLAY` and
  `DISPLAY` are present in that case, and winit would otherwise select Wayland,
  where an `xdg_toplevel` cannot provide placement, stacking, or click-through.
  `run_event_loop` refuses a Wayland event loop for the overlay rather than
  showing an unplaceable window.
- `src/x11.rs` is compiled only on Linux. It performs no overlay policy: it only
  re-raises the window winit created and never touches input, focus or scene
  state.

- Depends on `gr-core` scene + presenter types. No Tauri, no TauriSpecta, no
  specta. No overlay policy, session state, target geometry, settings
  persistence, or shortcut dispatch lives here.
- `gr-overlay` decides when to prepare, show, update, hide, and close;
  `gr-overlay-external` only renders the scene it is handed and applies
  click-through + placement.
- Scene + placement flow through a `crossbeam_channel` from the Tauri-bound
  caller into the dedicated thread, so the presenter side stays async-only.
- **One exception to "no session state here":** interactive ROI-edit mode
  needs a channel running the other way — a dragged corner has to reach the
  Tauri side so it can be persisted and pushed live into the OCR provider.
  That channel's receiver is returned directly from
  `EguiOverlayPresenter::new()` as a `crossbeam_channel::Receiver`, not
  routed through `gr_core::OverlayPresenter` — `gr-core` stays free of
  channel-library dependencies, and `gr-tauri` already depends on this crate
  concretely to construct the presenter in the first place. See "Interactive
  ROI-edit mode" below.

## Threading contract

- The event loop is **fully event-driven**: it parks in `ControlFlow::Wait` and
  redraws only when a command arrives or egui asks. Measured idle cost of a
  shown overlay is 0 ms CPU over a 10 s window. Pushing a command onto the
  channel is paired with an `EventLoopProxy::send_event(())` wake-up; the proxy
  is published through an `Arc<OnceLock<_>>` (`window::Waker`) before `run_app`
  starts, and anything queued before then is picked up by the loop's first
  `about_to_wait`. Do not reintroduce an unconditional `request_redraw` — it
  makes `WM_PAINT` fire back-to-back and turns the thread into a busy spin.
- egui's repaint request **must** be honored: `Context::run` sizes an `Area`
  from the previous pass, so the branding pill and volume OSD are still
  unplaced after one pass and render blank unless the returned
  `repaint_delay` drives another. `schedule_repaint` maps it to
  `request_redraw` (zero delay) or `ControlFlow::WaitUntil` (finite), which is
  what keeps the loop event-driven while still settling multi-pass layout.
- **`egui_state.on_window_event`'s `EventResponse.repaint` must bridge to
  `request_redraw`** (`LoopState::window_event` does). The loop parks in
  `ControlFlow::Wait`, so a mouse event egui reacted to never becomes a frame
  on its own — and `ui.interact` (the whole ROI drag mechanic) only runs inside
  a painted frame. Dropping this bridge was why edit mode drew boxes and
  handles that could be seen but not dragged. This is *not* the banned
  unconditional redraw: it fires only on input events, which the window never
  receives while click-through, so idle cost stays 0 ms.
- The thread itself lives for the app's lifetime; the **window** follows the
  port's lifecycle. `Prepare` builds window + GL context + painter, `Close`
  drops all three (after `Painter::destroy` with the context current) and
  leaves the loop parked, so a second session can prepare again and an app
  that never shows the overlay holds no GL context at all.
- **Teardown order is load-bearing on X11.** The GLX window surface must be
  destroyed before the X11 window: `glXDestroyWindow` after `XDestroyWindow`
  leaves a `GLXBadWindow` error pending, and winit reports it from the next
  call that checks Xlib errors — the `XDestroyIC` in its `DestroyNotify`
  handler — as `Failed to destroy input context`. That `expect` panics the
  `egui-overlay` thread; subsequent presenter commands then fail with
  "overlay event loop is not running: sending on a disconnected channel", which
  is the retained overlay notice in the UI. `Renderer` therefore owns a nested
  `GlResources` (`painter`, `surface`, `context`) declared **before** `window`.
  Rust drops struct fields in declaration order; `GlResources::drop` destroys
  the painter while the surface/context are alive, then the surface, then the
  context, and only then the window. Do not flatten those fields back into
  `Renderer` or move `window` above `gl`. `clear_to_transparent` temporarily
  uses `SwapInterval::DontWait` for its three initialization swaps (they are
  not presented frames and can otherwise block for seconds on XWayland), then
  restores `Wait(1)` for normal frame pacing.
- Regression: `crates/gr-overlay-external/tests/overlay_lifecycle.rs` runs three
  production `prepare → show → close` cycles plus a final `prepare`/`close`. It
  is opt-in locally (`GR_OVERLAY_LIFECYCLE_TEST=1`) because it needs an X11
  display. Linux CI runs it under `xvfb-run` on native and full PRs.
  This is the test that distinguishes "we hid the panic" from "the event loop
  survives teardown".

## Command lifetime and renderer failure contract

- Every `CommandEnvelope` carries the orchestrator's lifecycle `generation`, an
  absolute `deadline` and a `cancelled` flag in addition to the
  acknowledgement channel. The presenter sets `cancelled` when `recv_timeout`
  gives up, and `set_lifecycle_generation` (a non-blocking atomic store, never
  a renderer round trip) tags every later envelope.
- `src/lifecycle.rs` is the single production path that decides whether a
  drained command may have side effects. It checks validity **before** any
  effect and again **after** the slow `ensure_renderer` step. A command that
  expired, was cancelled, belongs to a superseded generation, or belongs to a
  generation whose renderer already failed is discarded without showing,
  hiding (except the fail-safe `Hide`), or enabling input. A renderer created
  by a now-invalid `Prepare`/`Update` is retired instead of left resident.
- A newer generation is a hard boundary: the loop retires the previous
  window/GL/interactive state before handling the first command of the new
  generation. This is what makes `timeout -> Close -> new session` safe; a
  stale `Close` from a retired generation is ignored so it cannot destroy the
  new session's window.
- `Hide` is always honoured (deadline, cancellation, even a superseded
  generation) because it can only reduce on-screen exposure. `Close` is
  honoured after its deadline but only for the generation that still owns the
  renderer.
- Render/context/swap failures are reported only after the failing renderer is
  dropped: `handle_render_failure` records the failed generation (shared with
  the presenter so queued show/capture commands are rejected), retires the
  window + retained scene + interactive state, then invokes
  `OverlayFailureSink` with `OverlayRenderFailure { generation, error }`. The
  sink runs on the renderer thread and must only enqueue; it must never call a
  presenter method (that would block on this same thread).
- The presenter refuses show/capture commands for a generation recorded as
  failed. The orchestrator must advance the generation (session boundary,
  `fail_closed`, or `handle_renderer_failure`) before a retry can rebuild.
  `Hide`/`Close` remain available for cleanup.

## Window contract

- The window is transparent, undecorated, non-resizable, always on top
  (`winit::window::WindowLevel::AlwaysOnTop`), and built with
  `with_visible(false)` plus `with_active(false)` — showing it must never pull
  focus off the game.
- **Linux X11 is a separate contract from Windows.** The window is created with
  `with_override_redirect(true)` and `_NET_WM_WINDOW_TYPE_NOTIFICATION`, so the
  window manager never focuses or decorates it and cannot override the exact
  portal-supplied placement. `src/x11.rs` keeps a second X11 connection and
  re-raises the override-redirect window on every painted frame (a game may
  raise/create its own window after we show); `WindowLevel::AlwaysOnTop` is only
  meaningful for managed windows, so it is not the mechanism here.
- X11 click-through uses `set_cursor_hittest(false)`, which maps to an empty
  XShape input region. Per-pixel transparency needs a compositing manager; the
  capability gate in `gr-os-linux` refuses to construct this presenter when
  `_NET_WM_CM_Sn` has no owner.
- **Wayland uses XWayland, never a native Wayland toplevel**: winit's
  `set_outer_position` and `set_window_level` are no-ops on Wayland, so the
  presenter forces its X11 backend (`new_with_xwayland(true)`) when `gr-os`
  reports `overlay_requires_xwayland()`. A Wayland session without a reachable
  XWayland display keeps the overlay capability false with a precise reason;
  a running XWayland backend is never silently treated as native Wayland.
- **Windows window state is the fiddliest part of this crate; the rules below
  are all verified empirically, don't "simplify" them.**
  - **`WS_EX_LAYERED` and blur-behind go together, in that order — never one
    without the other.** They solve different halves of the problem and each
    one alone is broken:
    - `WS_EX_LAYERED` + `SetLayeredWindowAttributes(.., 255, LWA_ALPHA)` is
      what makes mouse input route past the window.
    - `DwmEnableBlurBehindWindow` is what makes DWM honour the surface's
      per-pixel alpha.
    - Arming the layered attributes **tears down the blur-behind region**, so
      blur-behind must be re-armed *after* it. `apply_blur_behind` does both in
      the correct order; do not reorder them.

    Measured with `probe_transparency`, overlay over a known backdrop:

    | styles                                   | backdrop visible |
    |------------------------------------------|------------------|
    | blur-behind only                         | 97.8%            |
    | layered, blur-behind torn down           | **0%** (99% black) |
    | layered **+** blur-behind re-armed after | 97.8%            |

    The middle row is why this was long recorded here as "layered always
    breaks per-pixel alpha". That conclusion was wrong: it is losing
    blur-behind that breaks it, not layering. Note also that a `WS_EX_LAYERED`
    window renders *nothing at all* until its attributes are set — which is
    the real reason `Window::set_cursor_hittest(false)` is unusable, since it
    sets the style and never the attributes.
  - **`WS_EX_TRANSPARENT` and an `HTTRANSPARENT` `WM_NCHITTEST` reply are not
    sufficient for click-through.** With both in place and no `WS_EX_LAYERED`,
    a synthesized click was still swallowed by the overlay
    (`probe_click_groundtruth`, control passing). The `install_hittest_subclass`
    hook is kept as defence in depth, not as the mechanism.
  - Beware the probes: `WindowFromPoint` does **not** send `WM_NCHITTEST`, and
    a `SendMessage`'d `WM_NCHITTEST` does not exercise real input routing —
    both reported "click-through works" while clicks were in fact being
    swallowed. Only a synthesized click against a window underneath is
    ground truth; `probe_click_groundtruth.ps1` does exactly that, with a
    no-overlay control to prove the harness itself.
  - `WS_EX_TOOLWINDOW` + clearing `WS_EX_APPWINDOW` is what actually removes
    the taskbar button, and `WS_EX_NOACTIVATE` what stops focus theft.
    `WindowAttributesExtWindows::with_skip_taskbar(true)` alone did **not**
    survive (observed `WS_EX_APPWINDOW` still set), so `enforce_overlay_styles`
    applies them directly.
  - These have to be *enforced per painted frame*, not set once: winit
    recomputes the entire extended style from its own cached `WindowFlags` on
    every `set_outer_position` / `request_inner_size` / `set_visible`, and
    silently drops any style it does not know about.
  - `SetWindowLongPtrW` alone is not enough; the change sits in a cache until a
    `SetWindowPos(..., SWP_FRAMECHANGED)` commits it.
  - **DWM blur-behind must be re-armed after every frame change**, not just
    armed once at creation. `DwmEnableBlurBehindWindow` is what makes the
    window's per-pixel alpha authoritative — and a `SetWindowPos(...,
    SWP_FRAMECHANGED)` invalidates the
    region. Two frame changes land between creation and the first visible
    frame: winit's own (`WindowFlags::apply_diff` rewrites the whole
    `GWL_EXSTYLE` and commits it on `set_visible`) and the corrective one
    `enforce_overlay_styles` issues to restore the bits winit just wiped. With
    blur-behind armed only at creation the overlay therefore composites alpha 0
    as **opaque black on the very first show, every time** — a *deterministic*
    black background, distinct from the intermittent one `SWAPCHAIN_DEPTH`
    fixed. `refresh_overlay_compositing` pairs the two calls: it re-arms
    whenever `enforce_overlay_styles` reports it committed a correction, which
    is a reliable proxy for "a frame change happened" from either source, and
    keeps the re-arm off the idle path. The reveal and `Resized` paths arm
    unconditionally, and the hit-test subclass re-arms on
    `WM_DWMCOMPOSITIONCHANGED` / `WM_THEMECHANGED` / `WM_SETTINGCHANGE`
    (composition restart, RDP, or the user toggling *Transparency effects*).
  - Note the failure is silent: `DwmEnableBlurBehindWindow` still returns
    `S_OK` when arming a region that a later frame change will discard.
- **Triaging a black overlay, in order.** Every step below is a log line, so it
  can be done from a user's log file rather than by experiment:
  1. `overlay GL config selected` — `alpha_size` must be 8.
  2. `overlay framebuffer readback after transparent clear` (debug) — `a=0`
     means GL is writing real transparency, so the fault is in whether the
     window is composited at all; `a=255` means the drawable has no working
     alpha channel and no window-level fix will help.
  3. `overlay window revealed` — `layered` must be **true**, and there must be
     no `failed to set layered window attributes` warning (a layered window
     without attributes renders nothing).
  4. Then suspect the window geometry: does it exactly cover a monitor? That is
     `FLIP_EVASION_PADDING`'s job and the single most likely cause.
- `scratchpad/probe_transparency.ps1` and `probe_fullscreen.ps1` (in the
  session scratchpad) resolve this **without human eyes**: they put a solid
  magenta topmost window under the overlay, run it on top, screen-capture the
  region and report the magenta/black split. Screenshots are otherwise
  useless here — capture tools routinely composite a DWM-transparent window
  against black, so "it looks black in my screenshot" proves nothing. Rebuild
  that harness before trusting any visual report.
- The GL config is chosen by transparency support and alpha size, **not** by
  sample count: `ConfigTemplateBuilder` treats transparency as a preference, so
  the candidate list still contains opaque configs, and picking one gives an
  opaque window that hides the whole game.
- **Every buffer in the swap chain must be initialized, not just one.**
  `SWAPCHAIN_DEPTH` (3) is how many times `Renderer::clear_to_transparent`
  clears+swaps before the window is first shown and after every resize; both
  hand back buffers whose contents are undefined, and undefined alpha
  composites as an opaque black rectangle over the game. Drivers choose double
  or triple buffering with no portable way to ask, so under-counting leaves a
  stale buffer in rotation and the overlay comes up black on roughly every Nth
  window — the reported symptom was "every 3rd".
- For the same reason `REVEAL_FRAMES` full frames are painted after a reveal or
  resize rather than parking after the first. This matters because the scene is
  static and `gr-overlay`'s `update_frame` skips presenter updates when the
  frame is unchanged: without it a single bad buffer presented at reveal time
  stays on screen for the *entire session* instead of being corrected by the
  next 250 ms tick. It is a bounded countdown, so the loop still parks (idle
  cost stays 0 ms).
- Placement and size use physical pixels from `TargetGeometry`, applied with
  `set_outer_position` + `request_inner_size` (the only resize API winit 0.30
  exposes without rebuilding the window) and skipped when the placement is
  unchanged, since winit answers every `request_inner_size` with a `Resized`.
- **The window must never exactly cover a monitor** — see
  `FLIP_EVASION_PADDING`, which adds one pixel to both dimensions. Windows
  promotes a borderless always-on-top window whose bounds match the output
  exactly out of DWM composition into independent flip, scanning the surface
  straight out with no compositor to blend against. Per-pixel alpha is then
  discarded and the transparent background becomes **opaque black covering the
  whole screen**. This was the real "overlay has a black background" bug: it hit
  monitor-source sessions and maximized window targets (placement = the monitor
  rect) while windowed targets were fine, which is exactly the shape of the
  reports. Grow rather than shrink — the origin stays put, so no scene
  coordinate moves and no coverage is lost. Pad *both* axes: padding only the
  height grows a target that is already one pixel short onto the bad size.
- `OverlayScene.volume` carries the transient OSD value; only the egui
  thread reads it. There is no Tauri-side `OverlaySceneChanged` event any
  more — that channel was the SvelteKit overlay window's only consumer.

## File layout

- `src/lib.rs` — module map and `pub use EguiOverlayPresenter`. Crate-level
  `#![allow(unsafe_code)]` because `glow::Context::from_loader_function` +
  glutin's `create_context` / `create_window_surface` are `unsafe`.
- `src/presenter.rs` — `EguiOverlayPresenter`: a `Sender<CommandEnvelope>`
  plus the waker. Implements `gr_core::OverlayPresenter`, forwarding each
  method as one `OverlayCommand` (`show` delegates to `update`;
  `set_roi_edit_mode` sends `OverlayCommand::SetInteractive`). Every command
  carries a bounded reply channel and a lifecycle generation/deadline; the
  method blocks until the overlay thread acknowledges it, so a failed/dead
  event loop or a `build_renderer` failure (GL context, surface, painter,
  click-through) becomes an `OverlayError::Presenter` instead of a successful
  enqueue. A timeout marks the envelope cancelled so the command processor
  cannot apply it later. `new_with_failure_sink` forwards asynchronous
  render/context failures as `OverlayRenderFailure { generation, error }`;
  the composition root relays them to the overlay controller, never straight
  into the status store. `new()` returns `(Self,
  Receiver<RoiEditCommitted>)` — the second element is the ROI-edit reverse
  channel described above, not part of the `OverlayPresenter` trait.
- `src/lifecycle.rs` — `CommandProcessor` + `CommandEffects`: deadline,
  cancellation, generation and failed-renderer validation for drained
  commands. Tests inject a clock and fake effects, so a deadline elapsing
  during setup and a timeout-then-Close/new-session race are deterministic
  with no long sleeps.
- `src/roi_edit.rs` — `RoiEditCommitted { roi_name, rect }`, the payload sent
  on that reverse channel. `rect` is already normalized `[0, 1]` against the
  capture target's pixel dimensions the drag happened at.
- **One `egui::Context` per window.** The context is a field of `Renderer`, so
  it is built by `build_renderer` and dropped with the window it belongs to —
  the rule is structural, not a reassignment to remember. A `Context` uploads its font atlas
  exactly once, as a `textures_delta.set`, and the `Painter` that received it
  dies with the previous window; reusing the context hands the new painter
  meshes referencing a texture it never got. egui logs `Failed to find texture
  Managed(0)` and — because even solid fills sample the atlas's white texel —
  **the entire scene silently disappears**, leaving an overlay that paints
  nothing from the second window onwards (session restart, or switching capture
  source). Do not hoist the context back out to `LoopState` to make it "cheaper".
- `src/window.rs` — the `egui-overlay` thread's body: builds a `winit`
  event loop (with `winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(true)`
  / X11 / Wayland equivalents so this non-main thread can own a windowing
  surface), then dispatches commands against an `Option<Renderer>` holding the
  window, surface, context, painter, and `egui_winit::State`.
  Every `render_frame` calls `painter.clear(dimensions, [0,0,0,0])` before
  `paint_primitives` — the egui_glow docs explicitly require clearing the
  color buffer yourself, and without it the layer-compositor sees undefined
  alpha so the always-on-top transparent overlay shows up as invisible or
  with random garbage. `set_visible(true)` is paired with `request_redraw()`
  on `OverlayCommand::Update` so a newly visible window paints immediately.
- `src/commands.rs` — `OverlayCommand`, one variant per `OverlayPresenter`
  method, plus `SetInteractive(bool)` for ROI-edit mode.
- `examples/overlay_smoke.rs` — manual smoke test
  (`cargo run -p gr-overlay-external --example overlay_smoke [secs]`). Shows the
  overlay over a fixed screen rect so the things no unit test can cover —
  transparency, click-through, no taskbar button, and that anything paints at
  all — can be eyeballed or screenshotted. Takes an optional cycle count
  (`overlay_smoke <secs> <cycles>`) that destroys and rebuilds the window each
  round, which is the session stop/start path. Beware that many screen-capture
  tools composite a DWM-transparent window against black, so verify
  transparency on screen rather than from a screenshot.
- `src/scene.rs` — translates the `OverlayScene` into egui widgets
  (branding pill + ROI rectangles + transient volume OSD, scaled against
  `SoundSettings::VOLUME_MAX`). The window is sized to match the capture
  target's pixel dimensions, so all coordinates are in raw pixels; the layer
  `Id`s and stroke are hoisted into statics since `draw` runs per frame.
  `draw` renders the plain hover-only boxes; `draw_interactive` is the
  ROI-edit-mode counterpart — see below.

## Interactive ROI-edit mode

`Ctrl+Alt+R` (default) toggles `gr_overlay::Overlay::toggle_roi_edit_mode`,
which calls `OverlayPresenter::set_roi_edit_mode(true)`. That flips this
crate from "click-through display" to "clickable, draggable ROI boxes" —
both halves of the click-through contract documented above have to bend for
this, carefully, without breaking the non-interactive case:

- **`OVERLAY_INTERACTIVE`** (`window.rs`) is a process-wide `AtomicBool`, not
  a field threaded through every call site. There is exactly one overlay
  window per process, and the hit-test subclass callback is a raw
  `extern "system" fn` with no way to close over `LoopState` — a global is
  the only thing both `enforce_overlay_styles` (every painted frame) and the
  subclass callback (every `WM_NCHITTEST`) can reach. `LoopState.interactive`
  is still the authoritative value; the static is the read-only mirror those
  two Win32-level call sites need. Set from `drain_commands`'s
  `SetInteractive` handler alongside the authoritative field.
- **`enforce_overlay_styles` actively strips `WS_EX_TRANSPARENT`** when
  interactive, rather than merely not re-adding it — every other bit
  (`WS_EX_LAYERED`, `WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE`) stays exactly as
  documented above, unconditionally, so alpha compositing and taskbar/focus
  behaviour are untouched. `WS_EX_NOACTIVATE` staying on is deliberate: the
  window can receive drag input via hit-testing without ever becoming the
  foreground/active window, so entering edit mode never steals focus from
  the game (and can't minimize an exclusive-fullscreen target).
- **The hit-test subclass answers real `WM_NCHITTEST` values** (falls through
  to `DefSubclassProc` instead of forcing `HTTRANSPARENT`) while interactive,
  so the window is actually hit-testable and clicks land on it.
- Toggling either bit is a **style change**, so it flows through the exact
  same self-healing `refresh_overlay_compositing` path a resize does —
  `drain_commands` just forces a `request_redraw()` so the flip is visible on
  the very next frame instead of waiting for a resize or the 250 ms tracker
  tick.
- **Drag mechanics live entirely in `scene::draw_interactive`,** not in
  `window.rs`: for each ROI it draws a body (whole-box `Sense::drag()`, moves
  the box) and four corner handles (`Sense::drag()` each, resize by feeding
  the dragged corner's new position and its fixed diagonal opposite into
  `egui::Rect::from_two_pos`, which sorts min/max for you regardless of drag
  direction). `RoiEditState` (owned by `LoopState`, cleared when interactive
  turns off) retains the live-dragged `egui::Rect` per ROI name so the box
  keeps showing its dragged position across frames instead of snapping back
  to the (stale, until the round trip lands) `OverlayScene` value. All of it
  only evaluates inside a painted frame — see the `EventResponse.repaint`
  bridge in "Threading contract" above; mouse events must trigger the frames
  that consume them or none of this runs.
- **A drag commits on release** (`Response::drag_stopped()`), not
  continuously — `draw_interactive` returns the committed edits for that
  frame, normalized `[0, 1]` against `scene.target_width`/`target_height`
  (the plain inverse of `RoiRect::scale_to`, since a released drag always
  saves as `RoiGeometry::Stretch` — see `gr-tauri`'s `roi_edit` module for
  why). `render_frame` sends each one on the `RoiEditCommitted` channel.
- Edit mode forces ROI boxes to render **regardless of the `show_rois`
  setting** — `gr-overlay`'s `resolve_frame` ORs its `edit_mode` flag into
  the existing `show_rois` gate — because you need to see a box to drag it.
  Center-line bands are skipped in interactive mode; they're an authoring
  aid for the pipeline, not relevant to repositioning a box.
