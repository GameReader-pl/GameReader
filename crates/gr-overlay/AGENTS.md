# AGENTS.md

`gr-overlay` is the Tauri-free overlay orchestrator. It owns persistent visibility, transient OSD presentation, scene construction, and target tracking over ports from `gr-core`.

## Dependencies

- `OverlayPresenter` renders and hides the surface, and owns its window's lifecycle (`prepare`/`close`).
- `TargetGeometry` resolves the active capture target in physical screen pixels.
- `OverlayRoiSource` exposes named OCR ROI specifications.
- `OverlayStatusSink` retains every operational transition/failure for the frontend. `session_started` publishes `idle` or `failed`, `toggle`/edit mode publish `visible`/`idle`, and presenter/geometry failures are published by the same path that fails closed. Geometry failures recover with `SelectMonitorSource`; presenter failures with `Retry`. A successful `show`/`update` return is the only proof of visibility — never an enqueue or a log line.
- No Tauri, Win32, audio, OCR implementation, or persistence dependency belongs here.

## State semantics

- Persistent visibility is user-controlled and only available during an enabled active session.
- Minimized targets hide the presenter without clearing persistent visibility; restoration shows it again.
- Geometry or presenter failure while tracking fails closed and clears persistent visibility.
- **Renderer lifecycle generations.** `Inner::generation` advances on every session start/stop, `fail_closed`, and asynchronous renderer failure. It is published to the presenter before the corresponding command, and every presenter command/asynchronous failure carries it. A failure or command from an older generation is discarded, so a late callback from a stopped session or a retired window cannot replace the current `Idle`/`Visible` state. `fail_closed` advances the generation before hiding, which retires the old renderer on the presenter side.
- **Asynchronous renderer failures are a controller transition, not a status-only write.** `Overlay::handle_renderer_failure` mirrors the presenter's retirement by clearing `visible`, `presented`, the tracker, the volume OSD and `edit_mode`, retains `Failed` with `Retry`, and performs **no presenter call** (it is invoked from a sink that originated on the renderer thread; a blocking presenter call there would deadlock). A late failure from a previous generation is ignored. The frontend's existing Retry is the ordinary `toggle`: because visibility was cleared, its first call takes the show branch, starts a new generation and recreates/re-shows a healthy window. A successful show is the only proof that clears the retained failure.
- Settings changes immediately hide disabled surfaces or refresh visible scene content.
- `flash_volume(volume)` owns the whole volume OSD: it applies the `enabled`/`show_volume` gate itself, paints the value onto the frame, and only *then* commits it to `Inner::current_volume` (which `resolve_frame` copies onto `OverlayScene::volume` for every later scene). Every path that ends an OSD goes through `Inner::cancel_osd`, which clears the value along with the timer — so a flash that never reaches the screen leaves nothing behind, and callers never set or clear it. Repeated flashes reset the timer.
- The OSD reuses the presented frame rather than resolving a new one (`Inner::resolve_osd_frame`): only the volume differs from what is on screen, and the tracker keeps `last_placement` / `last_scene` fresh, so a keypress does not pay a blocking geometry query plus a full ROI re-projection. It resolves normally when nothing is presented yet.
- The OSD works in **both** overlay states, and the difference is only what happens at each end: with the surface hidden the flash shows it and the timer hides it again; with the overlay toggled persistently visible the scene is repainted in place and the timer repaints without the OSD rather than hiding a surface the user asked for. No `force` is needed for either — `OverlayScene`'s `PartialEq` covers `volume`, so the frame diff already sees the change. Do not re-add an `inner.visible` early-return to `flash_volume` — that silently removes all volume feedback exactly when the overlay is on screen.
- Tracker and OSD generations prevent stale tasks from acting after toggles, session changes, or timer replacement.
- `session_started` calls `presenter.prepare()` (create the window, not shown) and `session_stopped` calls `presenter.close()` (destroy it) — the presenter's window tracks the session lifecycle, not the app's, so an idle app with no session running holds no hidden renderer window open. (`gr-overlay-external` honors this inside its event loop: `close` drops the window, GL context, and painter but keeps the thread parked, so a later `prepare` builds them again.)
- `Inner::edit_mode` is interactive ROI-edit mode, toggled by `Overlay::toggle_roi_edit_mode` (OCR sessions only — HOOK has no ROI/preset concept). Entering forces the overlay visible and calls `presenter.set_roi_edit_mode(true)`; `resolve_frame` ORs `edit_mode` into the `show_rois` gate so ROI boxes render (and, on the presenter side, become draggable) regardless of the setting. Leaving only flips interactivity back off — it does not hide the overlay, so a user who wants it gone presses the ordinary overlay toggle separately. `edit_mode` is force-cleared (with a matching `set_roi_edit_mode(false)`) by `session_started`, `session_stopped`, and `fail_closed`, so a session boundary or a presenter failure can never leave the window stuck interactive.

## File layout

- `src/controller.rs` — public handle, dependencies, lifecycle, and shared state.
- `src/frame.rs` — geometry resolution, scene construction, and presenter transitions.
- `src/tracker.rs` — 250 ms target tracker.
- `src/settings.rs` — live settings reactions.
- `src/osd.rs` — transient volume presentation.
- `src/tests.rs` — fake-port state-machine tests using paused Tokio time.
