use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use egui::Context as EguiContext;
use egui::ViewportId;
use egui_glow::Painter as EguiPainter;
use glutin::config::ConfigTemplateBuilder;
use glutin::context::PossiblyCurrentContext;
use glutin::context::{ContextAttributesBuilder, Version};
use glutin::display::GetGlDisplay;
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::DisplayBuilder;
use glutin_winit::GlWindow;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopBuilder, EventLoopProxy};
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{Window, WindowAttributes, WindowLevel};

use gr_core::{OverlayError, OverlayScene, PixelRect};

use crate::commands::CommandEnvelope;
use crate::lifecycle::{CommandEffects, CommandProcessor};
use crate::presenter::{FailedRenderer, OverlayFailureSink, OverlayRenderFailure};
use crate::roi_edit::RoiEditCommitted;
use crate::scene::{self, RoiEditState};
#[cfg(target_os = "linux")]
use crate::x11::X11Overlay;

/// Number of buffers to assume the swap chain has. Drivers pick double or
/// triple buffering on their own and there is no portable way to ask, so every
/// operation that has to leave *all* buffers in a known state repeats this
/// many times. Under-counting is what leaves one stale buffer in rotation —
/// the overlay then comes up opaque on roughly every Nth window.
const SWAPCHAIN_DEPTH: usize = 3;

/// Frames to paint after the window becomes visible, instead of parking after
/// the first. The scene is static, and `gr-overlay` skips presenter updates
/// when the frame is unchanged, so a single bad buffer presented at reveal
/// time would otherwise stay on screen for the entire session rather than
/// being corrected by the next tick.
const REVEAL_FRAMES: u8 = SWAPCHAIN_DEPTH as u8;

/// Extra pixels added to both of the overlay window's dimensions so it never
/// *exactly* covers a monitor.
///
/// Windows promotes a borderless, always-on-top window whose bounds match the
/// output exactly out of DWM composition and into independent flip, presenting
/// its surface straight to the display. That path has no compositor to blend
/// against, so per-pixel alpha is discarded and the overlay's cleared,
/// fully-transparent background is scanned out as **opaque black** — hiding the
/// game completely. It is the reason a monitor-source session (placement = the
/// whole monitor rect) and a maximized window target both went black while a
/// windowed target did not.
///
/// Measured on Windows 11 build 10.0.26200 (`probe_fullscreen`), overlay over a
/// known backdrop, sampling the composited result:
///
/// | overlay rect            | backdrop visible |
/// |-------------------------|------------------|
/// | 1000x700 windowed       | 97.8%            |
/// | 1920x1080 at (0,0)      | **0%** (98.9% black) |
/// | 1920x1079               | 98.9%            |
/// | 1920x1081 (this fix)    | 98.9%            |
///
/// Growing is chosen over shrinking so no coverage is lost and no scene
/// coordinate shifts: the origin is unchanged and the extra row and column fall
/// outside the capture target, where nothing is ever drawn. Applied
/// unconditionally rather than only when the placement matches a monitor —
/// detecting that needs monitor enumeration and DPI-correct comparison for
/// every target, while an always-on transparent edge costs nothing.
///
/// Padding **both** axes matters: with only the height padded, a target that is
/// already one pixel short of the monitor is grown *onto* the bad size and goes
/// black (observed directly — the 1920x1079 row above flipped to failing).
/// Padding both means hitting the exact monitor rect would require a target
/// that is 1px smaller in both dimensions *and* at the monitor's origin.
#[cfg(target_os = "windows")]
const FLIP_EVASION_PADDING: u32 = 1;
/// Linux/macOS composite the overlay through their normal window system;
/// they do not have DWM's independent-flip promotion. Use the exact portal
/// rectangle instead of growing a full-monitor overlay one pixel past it.
#[cfg(not(target_os = "windows"))]
const FLIP_EVASION_PADDING: u32 = 0;

/// Handle the presenter uses to wake this thread once a command has been
/// pushed onto the channel. Published by [`run_event_loop`] before the loop
/// starts, so the only commands that can miss a wake-up are the ones queued
/// before then — and those are picked up by the first `about_to_wait`.
pub(crate) type Waker = Arc<OnceLock<EventLoopProxy<()>>>;

/// Whether the overlay is currently in interactive ROI-edit mode. Read by
/// [`enforce_overlay_styles`] (every painted frame) and by the hit-test
/// subclass callback (every `WM_NCHITTEST`) to decide whether to keep the
/// window click-through or let it receive real mouse input.
///
/// A process-wide flag rather than a field threaded through both call sites:
/// there is exactly one overlay window per process, and the subclass
/// callback is a raw `extern "system" fn` with no way to close over
/// [`LoopState`] — see [`install_hittest_subclass`]. [`LoopState`] still owns
/// the authoritative `interactive` bool; this is the read-only mirror those
/// two call sites need.
static OVERLAY_INTERACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Drives the dedicated `std::thread` + winit event loop.
///
/// The loop is fully event-driven: it parks in `ControlFlow::Wait` and only
/// wakes for OS events or a `send_event` from the presenter's [`Waker`]. It
/// never requests a redraw on its own, so an idle overlay costs no CPU.
///
/// Always opts the builder into off-main-thread event loops so this thread
/// (which is *not* the process's main thread — Tauri owns that one) can
/// own its own window. On Windows, X11, and Wayland the platform-specific
/// `with_any_thread` extension lives behind a separate trait; on macOS the
/// event loop can already be created off the main thread, so the call is a
/// no-op.
pub(crate) fn run_event_loop(
    cmd_rx: Receiver<CommandEnvelope>,
    waker: Waker,
    edit_tx: Sender<RoiEditCommitted>,
    failure_sink: OverlayFailureSink,
    force_x11: bool,
    generation: Arc<AtomicU64>,
    failed_renderer: Arc<Mutex<Option<FailedRenderer>>>,
) {
    let mut builder = EventLoopBuilder::default();
    configure_off_main_thread(&mut builder, force_x11);
    let event_loop = match builder.build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            tracing::error!(%error, "failed to build egui event loop");
            return;
        }
    };
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::EventLoopExtWayland;
        if event_loop.is_wayland() {
            // The overlay is only constructed when an X11 transport exists
            // (native X11 or XWayland). Reaching Wayland here means the forced
            // backend was not honoured; the window would be an unplaceable
            // xdg_toplevel, so make the failure visible instead of showing an
            // overlay that cannot meet its contract.
            tracing::error!(
                "overlay event loop selected Wayland despite an X11 transport; refusing to create an unplaceable overlay"
            );
            return;
        }
        tracing::info!("overlay event loop backend: x11");
    }
    let _ = waker.set(event_loop.create_proxy());

    let mut state = LoopState::new(cmd_rx, edit_tx, failure_sink, generation, failed_renderer);
    if let Err(error) = event_loop.run_app(&mut state) {
        tracing::error!(%error, "egui event loop exited with error");
    }
}

#[cfg(target_os = "windows")]
fn configure_off_main_thread(builder: &mut EventLoopBuilder<()>, _force_x11: bool) {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    builder.with_any_thread(true);
}

#[cfg(target_os = "linux")]
fn configure_off_main_thread(builder: &mut EventLoopBuilder<()>, force_x11: bool) {
    // Both backends are compiled in (winit's `x11` + `wayland` features), and
    // both traits spell the method the same way, so call them fully qualified
    // to keep method resolution unambiguous.
    use winit::platform::wayland::EventLoopBuilderExtWayland;
    use winit::platform::x11::EventLoopBuilderExtX11;
    EventLoopBuilderExtX11::with_any_thread(builder, true);
    EventLoopBuilderExtWayland::with_any_thread(builder, true);
    if force_x11 {
        // Wayland session with a reachable XWayland display: both
        // `WAYLAND_DISPLAY` and `DISPLAY` are set, and winit's default order
        // would pick Wayland. Only the X11 backend can create an
        // override-redirect, globally positioned, click-through window.
        EventLoopBuilderExtX11::with_x11(builder);
    }
}

#[cfg(target_os = "macos")]
fn configure_off_main_thread(_builder: &mut EventLoopBuilder<()>, _force_x11: bool) {
    // macOS allows off-main-thread event loops without an opt-in flag.
}

/// Attributes shared by every platform, plus the Windows-only ones that keep
/// the overlay out of the taskbar and stop it stealing focus from the game.
fn overlay_window_attributes() -> WindowAttributes {
    let attrs = WindowAttributes::default()
        .with_title("GameReader overlay")
        .with_visible(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(true)
        // Showing the overlay must never pull focus off the game — a focus
        // change can minimize an exclusive-fullscreen target.
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_position(PhysicalPosition::new(0, 0))
        .with_inner_size(PhysicalSize::new(640_u32, 360_u32));
    #[cfg(target_os = "windows")]
    let attrs = {
        use winit::platform::windows::WindowAttributesExtWindows;
        // WS_EX_TOOLWINDOW: no "GameReader overlay" button in the taskbar.
        attrs.with_skip_taskbar(true)
    };
    #[cfg(target_os = "linux")]
    let attrs = {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        // Override-redirect keeps the WM from focusing the overlay, adding a
        // taskbar entry, or overriding our exact portal placement. The X11
        // path is only selected for an X11 session with a compositor (see
        // `gr_os_linux::overlay_support`). `X11Overlay::raise` is what keeps
        // an override-redirect window above a game that raises its own window
        // later; `AlwaysOnTop` only affects managed windows.
        attrs
            .with_override_redirect(true)
            .with_x11_window_type(vec![WindowType::Notification])
    };
    attrs
}

/// Forces the window state an overlay needs, and keeps forcing it.
///
/// **`WS_EX_LAYERED` and blur-behind must be applied together, in that order.**
/// Measured on Windows 11 build 10.0.26200 (`probe_transparency`), overlay over
/// a known backdrop:
///
/// | styles                                   | backdrop visible |
/// |------------------------------------------|------------------|
/// | blur-behind only                         | 97.8%            |
/// | layered, blur-behind torn down           | **0%** (99% black) |
/// | layered **+** blur-behind re-armed after | 97.8%            |
///
/// So layering does not inherently destroy per-pixel alpha — losing the
/// blur-behind region does. Both are needed: blur-behind is what makes DWM
/// honour the surface's alpha, and `WS_EX_LAYERED` is what makes mouse input
/// route past the window. `WS_EX_TRANSPARENT` and an `HTTRANSPARENT`
/// `WM_NCHITTEST` reply are *both* insufficient on their own — verified with
/// synthesized clicks against a window underneath (`probe_click_groundtruth`),
/// which the overlay swallowed while answering `HTTRANSPARENT` correctly.
/// See [`arm_layered_attributes`] for the other half of the layered contract.
///
/// The styles have to be *enforced* rather than set once: winit recomputes the
/// whole extended style from its own cached `WindowFlags` on every
/// `set_outer_position` / `request_inner_size` / `set_visible`, and silently
/// drops styles it does not know about. Re-applying per painted frame is two
/// syscalls and self-healing.
///
/// Returns `true` when a correction was actually committed — i.e. when a
/// `SetWindowPos(.., SWP_FRAMECHANGED)` was issued. That frame change
/// invalidates the DWM blur-behind region, so every caller has to re-arm it;
/// use [`refresh_overlay_compositing`] rather than calling this directly.
#[cfg(target_os = "windows")]
fn enforce_overlay_styles(window: &Window) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    let Some(hwnd) = window_hwnd(window) else {
        return false;
    };
    // WS_EX_TRANSPARENT + WS_EX_LAYERED: the pair that actually makes mouse
    // input route past the window (see `arm_layered_attributes`).
    // WS_EX_TOOLWINDOW (and clearing WS_EX_APPWINDOW): no taskbar button.
    // WS_EX_NOACTIVATE: never take focus from the game, even while
    // interactive — the overlay can receive drag input without becoming the
    // foreground window.
    //
    // WS_EX_TRANSPARENT is the one bit interactive ROI-edit mode flips: drop
    // it from `wanted` and add it to `unwanted` so a window that already has
    // it (the common case — non-interactive is the default) gets it
    // actively stripped instead of just not re-added.
    let interactive = OVERLAY_INTERACTIVE.load(std::sync::atomic::Ordering::Relaxed);
    let mut wanted = WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;
    let mut unwanted = WS_EX_APPWINDOW.0;
    if interactive {
        unwanted |= WS_EX_TRANSPARENT.0;
    } else {
        wanted |= WS_EX_TRANSPARENT.0;
    }
    let wanted = isize::try_from(wanted).unwrap_or(0);
    let unwanted = isize::try_from(unwanted).unwrap_or(0);
    // SAFETY: `hwnd` is the live handle for a window this thread owns for as
    // long as the renderer exists.
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let desired = (current | wanted) & !unwanted;
        if desired == current {
            return false;
        }
        tracing::debug!(
            from = format_args!("{current:#x}"),
            to = format_args!("{desired:#x}"),
            "overlay ex-style corrected"
        );
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        // Style changes sit in a cache until a SetWindowPos commits them.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    true
}

/// Re-asserts the overlay's extended styles and re-arms DWM blur-behind
/// whenever that required a frame change.
///
/// **This pairing is load-bearing.** The blur-behind region is what makes the
/// window's per-pixel alpha authoritative — and a `SetWindowPos(..,
/// SWP_FRAMECHANGED)` invalidates it, as does re-arming the layered attributes.
/// Arming it once at creation is not enough: winit itself issues a
/// frame change from `apply_diff` on `set_visible`, and
/// [`enforce_overlay_styles`] issues another to undo the extended-style wipe
/// that came with it. Between those two and the first painted frame the overlay
/// would otherwise be compositing alpha 0 as **opaque black** over the game.
///
/// Gating the re-arm on an actual correction keeps this off the idle path:
/// winit's own frame changes wipe our custom bits, so "styles drifted" is
/// exactly "a frame change happened", from either source.
fn refresh_overlay_compositing(window: &Window) {
    if enforce_overlay_styles(window) {
        apply_blur_behind(window);
    }
}

/// Makes the window click-through by answering `WM_NCHITTEST` with
/// `HTTRANSPARENT`, so hit-testing walks past it to the game underneath —
/// unless [`OVERLAY_INTERACTIVE`] is set, in which case the message falls
/// through to `DefSubclassProc` for real hit-testing, letting ROI-edit drags
/// land on the window.
///
/// This is defence in depth, **not** the primary mechanism: measured with
/// synthesized clicks (`probe_click_groundtruth`), an overlay answering
/// `HTTRANSPARENT` here still swallowed every click until `WS_EX_LAYERED` was
/// added. `WS_EX_LAYERED | WS_EX_TRANSPARENT` is what actually routes input
/// past the window; this keeps the hit test honest for anything that asks the
/// window directly. `SetWindowSubclass` composes with winit's own window
/// procedure instead of replacing it.
#[cfg(target_os = "windows")]
fn install_hittest_subclass(window: &Window) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        HTTRANSPARENT, WM_DWMCOMPOSITIONCHANGED, WM_NCHITTEST, WM_SETTINGCHANGE, WM_THEMECHANGED,
    };

    unsafe extern "system" fn proc_(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_NCHITTEST && !OVERLAY_INTERACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
            return LRESULT(HTTRANSPARENT as isize);
        }
        // Each of these resets DWM's per-window state, dropping the blur-behind
        // region the overlay's per-pixel alpha depends on: composition
        // restarts and RDP transitions (`WM_DWMCOMPOSITIONCHANGED`), and the
        // user toggling Settings > Personalization > Colors > Transparency
        // effects mid-session (`WM_THEMECHANGED` / `WM_SETTINGCHANGE`). Re-arm
        // and fall through so the rest of the chain still sees the message.
        if matches!(
            msg,
            WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED | WM_SETTINGCHANGE
        ) {
            arm_blur_behind(hwnd);
        }
        // SAFETY: forwarding the message we were handed to the rest of the
        // subclass chain, exactly as the API requires.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    let Some(hwnd) = window_hwnd(window) else {
        return false;
    };
    // SAFETY: `hwnd` is live and owned by this thread; the subclass is removed
    // implicitly when the window is destroyed at the end of the thread's life.
    if unsafe { SetWindowSubclass(hwnd, Some(proc_), HITTEST_SUBCLASS_ID, 0) }.as_bool() {
        return true;
    }
    // Layered styles are the primary click-through mechanism on Windows, so a
    // failed defence-in-depth subclass is not fatal.
    tracing::warn!("failed to install hit-test subclass; overlay may swallow clicks");
    true
}

#[cfg(target_os = "windows")]
const HITTEST_SUBCLASS_ID: usize = 1;

/// Arms the DWM blur-behind region on `hwnd`, which is what makes per-pixel
/// alpha authoritative. Must be armed *after* the layered attributes, which
/// tear the region down; see [`apply_blur_behind`].
///
/// winit does this during `CreateWindowEx` for `with_transparent(true)`, but
/// the region does not survive the frame changes that follow — winit's own on
/// `set_visible`, and the corrective one `enforce_overlay_styles` issues. It is
/// the single mechanism standing between "alpha 0 is see-through" and "alpha 0
/// composites as opaque black", so it has to be re-armed after every one of
/// them; see [`refresh_overlay_compositing`].
///
/// Takes a raw `HWND` rather than a `&Window` so the hit-test subclass can
/// re-arm from inside the window procedure, where no `Window` is in scope.
///
/// An empty region (`CreateRectRgn(0, 0, -1, -1)`) means "blur nothing"; the
/// call is made for its side effect of enabling the alpha path, the same trick
/// winit itself uses. Re-arming is idempotent.
#[cfg(target_os = "windows")]
fn arm_blur_behind(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::TRUE;
    use windows::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};

    // SAFETY: `hwnd` is live for as long as the renderer exists, and the
    // region is deleted right after the call that consumes it.
    unsafe {
        let region = CreateRectRgn(0, 0, -1, -1);
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: TRUE,
            hRgnBlur: region,
            fTransitionOnMaximized: false.into(),
        };
        if let Err(error) = DwmEnableBlurBehindWindow(hwnd, &blur) {
            tracing::warn!(%error, "failed to arm DWM blur-behind; overlay will be opaque");
        }
        let _ = DeleteObject(region.into());
    }
}

/// Gives the layered window its attributes. **A `WS_EX_LAYERED` window renders
/// nothing at all until this is called** — that is the trap behind the old
/// "layered is always black" conclusion, and behind winit's
/// `set_cursor_hittest(false)`, which sets the style without ever setting the
/// attributes.
///
/// `LWA_ALPHA` with `255` asks DWM to composite the window with no
/// constant-alpha reduction, leaving the surface's own per-pixel alpha (via the
/// blur-behind region) to do the work.
///
/// Sets the style bit itself rather than relying on [`enforce_overlay_styles`]
/// having already run: `SetLayeredWindowAttributes` returns `E_INVALIDARG`
/// unless `WS_EX_LAYERED` is *already* present, and winit defers its own style
/// writes onto the window thread's message queue, so the style is routinely
/// back at its baseline by the time this runs. That race was observed directly
/// — the call failed with `ex_style=0x40118`, i.e. no layered bit.
#[cfg(target_os = "windows")]
fn arm_layered_attributes(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, GWL_EXSTYLE, LWA_ALPHA,
        WS_EX_LAYERED,
    };

    // SAFETY: `hwnd` is the live handle for a window this thread owns.
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if let Ok(bit) = isize::try_from(WS_EX_LAYERED.0) {
            if current & bit == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, current | bit);
            }
        }
        if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            tracing::warn!(
                %error,
                ex_style = format_args!("{style:#x}"),
                "failed to set layered window attributes; overlay will render nothing"
            );
        }
    }
}

/// Re-applies both halves of the compositing contract. Order is load-bearing:
/// the layered attributes go on first, then the blur-behind region, because
/// arming the layered path is what tears the region down.
#[cfg(target_os = "windows")]
fn apply_blur_behind(window: &Window) {
    if let Some(hwnd) = window_hwnd(window) {
        arm_layered_attributes(hwnd);
        arm_blur_behind(hwnd);
    }
}

/// Logs the extended style the window ended up with, so a black or
/// click-swallowing overlay can be triaged from a user's log file.
/// `layered` must be **true** — it is half the compositing contract and all of
/// the click-through — and if it is true while the overlay is still black,
/// suspect the blur-behind region or the window geometry
/// ([`FLIP_EVASION_PADDING`]) instead. Called once per reveal, not per frame.
#[cfg(target_os = "windows")]
fn log_overlay_window_state(window: &Window) {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED};

    let Some(hwnd) = window_hwnd(window) else {
        return;
    };
    // SAFETY: `hwnd` is the live handle for a window this thread owns.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let layered = isize::try_from(WS_EX_LAYERED.0).is_ok_and(|bit| style & bit != 0);
    tracing::info!(
        ex_style = format_args!("{style:#x}"),
        layered,
        "overlay window revealed"
    );
}

#[cfg(not(target_os = "windows"))]
fn apply_blur_behind(_window: &Window) {}

#[cfg(not(target_os = "windows"))]
fn log_overlay_window_state(_window: &Window) {}

#[cfg(not(target_os = "windows"))]
fn install_hittest_subclass(window: &Window) -> bool {
    match window.set_cursor_hittest(false) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(
                %error,
                "failed to make overlay click-through; refusing to show an input-blocking window"
            );
            false
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn enforce_overlay_styles(_window: &Window) -> bool {
    false
}

#[cfg(target_os = "windows")]
fn window_hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use winit::raw_window_handle::RawWindowHandle;

    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(windows::Win32::Foundation::HWND(
        win32.hwnd.get() as *mut std::ffi::c_void
    ))
}

/// The GL objects tied to one window.
///
/// Field order is load-bearing: `painter` is destroyed first, then the GLX/EGL
/// window surface, then the context. The surface must be gone before
/// [`Renderer::window`] because `glXDestroyWindow` after the underlying X11
/// window would raise `GLXBadWindow`. Winit then reports that stale error on
/// its next request that checks Xlib errors — typically the `XDestroyIC` it
/// issues from `DestroyNotify` — and panics inside its event processor
/// (`Failed to destroy input context`), taking the whole overlay thread down.
/// Keeping the GL objects in this nested struct makes the ordering structural:
/// `Renderer` drops this field before its `window` field, and `Drop` here
/// destroys the painter while the surface/context are still alive.
struct GlResources {
    painter: EguiPainter,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
}

impl GlResources {
    fn make_current(&self) -> Result<(), glutin::error::Error> {
        self.context.make_current(&self.surface)
    }

    fn destroy_painter(&mut self) {
        if self.make_current().is_ok() {
            self.painter.destroy();
        } else {
            tracing::warn!(
                "failed to make the overlay GL context current while closing; painter resources may leak"
            );
        }
    }
}

impl Drop for GlResources {
    fn drop(&mut self) {
        // Defence in depth for every early return in `build_renderer`: the
        // painter must release its GL objects before the surface goes away.
        // `Painter::destroy` is idempotent.
        self.destroy_painter();
    }
}

/// The window and every GPU resource tied to it. Built on `Prepare`/`Update`
/// and dropped whole on `Close`, so an overlay-less app holds no GL context.
struct Renderer {
    /// Declared before `window` on purpose; see [`GlResources`]. Rust drops
    /// struct fields in declaration order, so the GL surface and context are
    /// destroyed while the X11 window still exists.
    gl: GlResources,
    window: Window,
    /// Lives here, not on [`LoopState`], because a `Context` uploads its font
    /// atlas exactly once — as a `textures_delta.set` on the first pass that
    /// needs it — and the `Painter` that received it dies with this struct.
    /// Reusing a context across a rebuild would hand the new painter a mesh
    /// referencing a `Managed(0)` it never got: egui logs "Failed to find
    /// texture" and, because even solid fills sample the atlas's white texel,
    /// the whole scene silently drops out. The symptom is an overlay that
    /// paints *nothing* from the second window onwards (session restart, or
    /// switching capture source). Owning it here makes that impossible.
    egui_ctx: EguiContext,
    egui_state: egui_winit::State,
    last_placement: Option<PixelRect>,
    /// Counts down the extra frames owed after a reveal or resize. See
    /// [`REVEAL_FRAMES`].
    reveal_frames: u8,
    /// X11-only re-raise handle for the override-redirect window.
    #[cfg(target_os = "linux")]
    x11: Option<X11Overlay>,
}

struct LoopState {
    cmd_rx: Receiver<CommandEnvelope>,
    edit_tx: Sender<RoiEditCommitted>,
    failure_sink: OverlayFailureSink,
    renderer: Option<Renderer>,
    /// The scene to paint. Retained rather than consumed, because a redraw can
    /// also be triggered by a `Resized` that our own `request_inner_size`
    /// caused — that repaint must render the same scene at the new size.
    frame: Option<OverlayScene>,
    /// Mirrors [`OVERLAY_INTERACTIVE`] — this is the authoritative value;
    /// the static is the read-only copy the style-enforcement and hit-test
    /// code (which can't reach `LoopState`) consult.
    interactive: bool,
    roi_edit_state: RoiEditState,
    /// Generation supplied by the orchestrator. Every command carries the
    /// generation that issued it; a command from a retired lifecycle never
    /// shows, hides (except as a fail-safe), or captures input.
    generation: Arc<AtomicU64>,
    applied_generation: u64,
    /// Generation of the renderer that reported an asynchronous failure.
    /// Shared with the presenter so it can reject show/capture commands until
    /// the orchestrator starts a new generation.
    failed_renderer: Arc<Mutex<Option<FailedRenderer>>>,
}

impl LoopState {
    fn new(
        cmd_rx: Receiver<CommandEnvelope>,
        edit_tx: Sender<RoiEditCommitted>,
        failure_sink: OverlayFailureSink,
        generation: Arc<AtomicU64>,
        failed_renderer: Arc<Mutex<Option<FailedRenderer>>>,
    ) -> Self {
        let applied_generation = generation.load(Ordering::Acquire);
        Self {
            cmd_rx,
            edit_tx,
            failure_sink,
            renderer: None,
            frame: None,
            interactive: false,
            roi_edit_state: RoiEditState::default(),
            generation,
            applied_generation,
            failed_renderer,
        }
    }

    fn drain_commands(&mut self, event_loop: &ActiveEventLoop) {
        while let Ok(envelope) = self.cmd_rx.try_recv() {
            let CommandEnvelope {
                command,
                reply,
                generation,
                deadline,
                cancelled,
            } = envelope;
            let result = {
                let mut processor = CommandProcessor::with_applied(
                    Arc::clone(&self.generation),
                    self.applied_generation,
                    Arc::clone(&self.failed_renderer),
                );
                let mut effects = LiveCommandEffects {
                    renderer: &mut self.renderer,
                    frame: &mut self.frame,
                    interactive: &mut self.interactive,
                    roi_edit_state: &mut self.roi_edit_state,
                    event_loop,
                };
                let result = processor.process(
                    generation,
                    deadline,
                    &cancelled,
                    command,
                    &mut effects,
                    &Instant::now,
                );
                self.applied_generation = processor.applied_generation();
                result
            };
            let _ = reply.send(result);
        }
    }

    /// Releases the GL resources the painter allocated before dropping the
    /// context that owns them, then tears the window down.
    fn close_renderer(&mut self) {
        close_renderer(&mut self.renderer);
    }

    /// Destroys the renderer together with the retained scene and every piece
    /// of input state that belonged to it. Used when a lifecycle boundary or
    /// an asynchronous render failure retires the window.
    fn retire_renderer(&mut self) {
        self.frame = None;
        self.reset_interactive();
        self.close_renderer();
    }

    fn reset_interactive(&mut self) {
        self.interactive = false;
        OVERLAY_INTERACTIVE.store(false, Ordering::Relaxed);
        self.roi_edit_state.clear();
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window.request_redraw();
        }
    }

    /// Paints the current scene. Returns how long egui wants to wait before the
    /// next pass and, when the renderer failed, the error that must retire it.
    fn render_frame(&mut self) -> RenderOutcome {
        let Some(scene) = self.frame.as_ref() else {
            return RenderOutcome::default();
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return RenderOutcome::default();
        };

        if !renderer.gl.surface.is_current(&renderer.gl.context) {
            if let Err(error) = renderer.gl.context.make_current(&renderer.gl.surface) {
                tracing::warn!(%error, "failed to make GL context current");
                return RenderOutcome::failed(OverlayError::Presenter(format!(
                    "the overlay GL context could not be activated: {error}"
                )));
            }
        }

        // winit's own placement/visibility calls reset the extended style, so
        // reassert click-through + taskbar suppression before presenting —
        // and re-arm blur-behind if that took a frame change, or this frame
        // composites its alpha-0 background as opaque black.
        refresh_overlay_compositing(&renderer.window);
        // Keep the override-redirect X11 window above a game that raised or
        // re-created its own window since the previous frame. On Windows the
        // same job is done by the layered/always-on-top styles.
        renderer.raise_x11();
        // Log the *settled* style, once per reveal: the reveal path itself
        // still sees winit's wiped value, which would be misleading.
        if renderer.reveal_frames == REVEAL_FRAMES {
            log_overlay_window_state(&renderer.window);
        }

        let interactive = self.interactive;
        let roi_edit_state = &mut self.roi_edit_state;
        let mut committed_edits: Vec<RoiEditCommitted> = Vec::new();
        let raw_input = renderer.egui_state.take_egui_input(&renderer.window);
        let egui::FullOutput {
            platform_output,
            mut textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = renderer.egui_ctx.run_ui(raw_input, |ui| {
            if interactive {
                committed_edits = scene::draw_interactive(ui.ctx(), scene, roi_edit_state);
            } else {
                scene::draw(ui.ctx(), scene);
            }
        });
        for edit in committed_edits {
            if self.edit_tx.send(edit).is_err() {
                tracing::warn!("ROI-edit channel closed; dropping committed edit");
            }
        }
        // egui sizes an `Area` from the previous pass's measurements, so the
        // branding pill and volume OSD are still unplaced after a single pass
        // and ask to be drawn again. Dropping this request leaves them blank.
        let repaint_after = viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .filter(|delay| *delay < Duration::MAX);
        renderer
            .egui_state
            .handle_platform_output(&renderer.window, platform_output);

        for (id, deltas) in textures_delta.set.drain() {
            for image_delta in &deltas {
                renderer.gl.painter.set_texture(id, image_delta);
            }
        }
        let clipped = renderer.egui_ctx.tessellate(shapes, pixels_per_point);
        let size = renderer.window.inner_size();
        let dimensions: [u32; 2] = [size.width.max(1), size.height.max(1)];
        // egui_glow's `paint_primitives` does not clear the framebuffer — its
        // docs say "You are expected to have cleared the color buffer before
        // calling this." Without this, the layer composition sees undefined
        // alpha and the transparent overlay shows up as invisible or random
        // garbage when toggled visible.
        renderer.gl.painter.clear(dimensions, [0.0, 0.0, 0.0, 0.0]);
        renderer
            .gl
            .painter
            .paint_primitives(dimensions, pixels_per_point, &clipped);
        for id in textures_delta.free.drain() {
            renderer.gl.painter.free_texture(id);
        }
        if let Err(error) = renderer.gl.surface.swap_buffers(&renderer.gl.context) {
            tracing::warn!(%error, "swap_buffers failed");
            return RenderOutcome::failed(OverlayError::Presenter(format!(
                "the overlay frame could not be presented: {error}"
            )));
        }
        // Keep painting until every buffer in the swap chain has had a real
        // frame in it, then let the loop park.
        if renderer.reveal_frames > 0 {
            renderer.reveal_frames -= 1;
            return RenderOutcome::repaint(Duration::ZERO);
        }
        RenderOutcome::settled(repaint_after)
    }

    /// Retires the renderer that just failed and reports the failure against
    /// the generation it belonged to. The presenter already refuses to reuse
    /// this generation, so the orchestrator's retry starts a new one and
    /// rebuilds the window from scratch.
    fn handle_render_failure(&mut self, error: OverlayError) {
        let generation = self.applied_generation;
        tracing::warn!(
            %error,
            generation,
            "overlay renderer failed; retiring the window for a clean retry"
        );
        // Publish the failure marker before dropping resources so a command
        // that was enqueued around the failure cannot rebuild the same
        // generation. The processor consults this record before side effects.
        *self
            .failed_renderer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(FailedRenderer {
            generation,
            reason: error.to_string(),
        });
        self.retire_renderer();
        (self.failure_sink)(OverlayRenderFailure { generation, error });
    }

    /// Applies egui's repaint request without ever falling back to polling: a
    /// zero delay redraws now, a finite delay parks the loop until it elapses,
    /// and no request at all leaves `ControlFlow::Wait` in place.
    fn schedule_repaint(&self, event_loop: &ActiveEventLoop, repaint_after: Option<Duration>) {
        let Some(delay) = repaint_after else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        if delay.is_zero() {
            event_loop.set_control_flow(ControlFlow::Wait);
            if let Some(renderer) = self.renderer.as_ref() {
                renderer.window.request_redraw();
            }
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + delay));
        }
    }
}

/// Result of one painted frame. `failure` is reported only after the renderer
/// borrow has ended, so the window can be torn down safely.
#[derive(Debug, Default)]
struct RenderOutcome {
    repaint_after: Option<Duration>,
    failure: Option<OverlayError>,
}

impl RenderOutcome {
    fn repaint(delay: Duration) -> Self {
        Self {
            repaint_after: Some(delay),
            failure: None,
        }
    }

    fn settled(repaint_after: Option<Duration>) -> Self {
        Self {
            repaint_after,
            failure: None,
        }
    }

    fn failed(error: OverlayError) -> Self {
        Self {
            repaint_after: None,
            failure: Some(error),
        }
    }
}

fn ensure_renderer(
    renderer: &mut Option<Renderer>,
    event_loop: &ActiveEventLoop,
) -> Result<(), String> {
    if renderer.is_some() {
        return Ok(());
    }
    *renderer = Some(build_renderer(event_loop)?);
    Ok(())
}

fn close_renderer(renderer: &mut Option<Renderer>) {
    let Some(mut renderer) = renderer.take() else {
        return;
    };
    // Explicit destruction here is what the close path logs; `GlResources`'
    // Drop repeats it (idempotently) for every early-return path. The actual
    // teardown order is enforced by the `Renderer` field order: `gl` (painter,
    // surface, context) is dropped before `window`.
    renderer.gl.destroy_painter();
    drop(renderer);
    tracing::info!("egui overlay window closed");
}

/// The window-facing side of one drained command. It borrows the individual
/// state fields so the command processor can own the validity rules without
/// borrowing the whole [`LoopState`].
struct LiveCommandEffects<'a> {
    renderer: &'a mut Option<Renderer>,
    frame: &'a mut Option<OverlayScene>,
    interactive: &'a mut bool,
    roi_edit_state: &'a mut RoiEditState,
    event_loop: &'a ActiveEventLoop,
}

impl CommandEffects for LiveCommandEffects<'_> {
    fn renderer_present(&self) -> bool {
        self.renderer.is_some()
    }

    fn ensure_renderer(&mut self) -> Result<(), String> {
        ensure_renderer(self.renderer, self.event_loop)
    }

    fn apply_update(&mut self, placement: PixelRect, scene: OverlayScene) -> Result<(), String> {
        *self.frame = Some(scene);
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("overlay renderer disappeared after creation".to_owned());
        };
        // Resize *before* asking for the redraw: winit answers
        // `request_inner_size` with a `Resized` event, and the paint has to
        // happen at the settled size or it lands in a framebuffer that is
        // about to be replaced.
        renderer.apply_placement(&placement);
        if !renderer.window.is_visible().unwrap_or(false) {
            renderer.window.set_visible(true);
            renderer.raise_x11();
            // winit's `set_visible` rewrites the whole extended style and
            // commits it with SWP_FRAMECHANGED, which drops the blur-behind
            // region. Re-arm here rather than waiting for the drift check in
            // the paint, so the very first visible frame is already correct.
            apply_blur_behind(&renderer.window);
            renderer.reveal_frames = REVEAL_FRAMES;
        }
        renderer.window.request_redraw();
        Ok(())
    }

    fn hide(&mut self) {
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window.set_visible(false);
        }
    }

    fn retire_renderer(&mut self) {
        *self.frame = None;
        self.reset_interactive();
        close_renderer(self.renderer);
    }

    fn set_interactive(&mut self, enabled: bool) {
        *self.interactive = enabled;
        OVERLAY_INTERACTIVE.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.roi_edit_state.clear();
        }
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window.request_redraw();
        }
    }

    fn reset_interactive(&mut self) {
        *self.interactive = false;
        OVERLAY_INTERACTIVE.store(false, Ordering::Relaxed);
        self.roi_edit_state.clear();
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window.request_redraw();
        }
    }
}

impl ApplicationHandler for LoopState {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        // The window is created on demand from `Prepare`/`Update`, not here,
        // so an app whose overlay is never shown holds no GL context.
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: ()) {
        self.drain_commands(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let event_response = renderer
            .egui_state
            .on_window_event(&renderer.window, &event);
        // The loop parks in `ControlFlow::Wait`, so an input event egui reacted
        // to must explicitly trigger the frame that consumes it. Without this
        // bridge, interactive ROI drags accumulate in egui state but
        // `ui.interact` never runs, and nothing can be dragged.
        if event_response.repaint {
            renderer.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => {
                // `gr-overlay` owns the overlay lifecycle — a stray close is
                // ignored; only `OverlayCommand::Close` tears the window down.
            }
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) =
                    (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                {
                    renderer.gl.surface.resize(&renderer.gl.context, w, h);
                    // The reallocated buffers hold undefined contents until the
                    // repaints below land.
                    renderer.clear_to_transparent();
                    // A resize is a frame change too, so the blur-behind region
                    // has to be re-armed alongside the buffer clear.
                    apply_blur_behind(&renderer.window);
                    renderer.reveal_frames = REVEAL_FRAMES;
                }
                renderer.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let outcome = self.render_frame();
                if let Some(error) = outcome.failure {
                    self.handle_render_failure(error);
                }
                self.schedule_repaint(event_loop, outcome.repaint_after);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Picks up anything queued before the waker was published; afterwards
        // the proxy wakes us, so this does not poll.
        self.drain_commands(event_loop);
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        // A `WaitUntil` deadline that egui asked for has elapsed.
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            if let Some(renderer) = self.renderer.as_ref() {
                renderer.window.request_redraw();
            }
        }
    }
}

fn build_renderer(event_loop: &ActiveEventLoop) -> Result<Renderer, String> {
    let attrs = overlay_window_attributes();

    let template = ConfigTemplateBuilder::new()
        .with_alpha_size(8)
        .with_transparency(true);
    let display_builder = DisplayBuilder::new().with_window_attributes(Some(attrs));
    let (window, gl_config) = match display_builder.build(event_loop, template, |configs| {
        // A per-pixel-transparent overlay needs a config that actually carries
        // an alpha channel — `ConfigTemplateBuilder` treats transparency as a
        // preference, so the surviving list can still contain opaque configs,
        // and picking by sample count alone yields an opaque window that hides
        // the whole game.
        //
        // Rank on `alpha_size`, NOT `supports_transparency()`: on Windows/WGL
        // that flag reports `Some(false)` even for configs that composite
        // perfectly transparently (it describes EGL/X11 visual transparency),
        // so keying off it would be meaningless here.
        configs
            .reduce(|best, candidate| {
                let score = |config: &glutin::config::Config| {
                    (
                        config.alpha_size() >= 8,
                        // Fewer samples: MSAA buys nothing for flat rectangles
                        // and costs fill rate on every frame.
                        config.num_samples() == 0,
                    )
                };
                if score(&candidate) > score(&best) {
                    candidate
                } else {
                    best
                }
            })
            .expect("the display builder only offers non-empty GL config candidates")
    }) {
        Ok((Some(window), gl_config)) => (window, gl_config),
        Ok((None, _)) => {
            tracing::error!("glutin DisplayBuilder returned no window");
            return Err("the display backend returned no overlay window".to_owned());
        }
        Err(error) => {
            tracing::error!(%error, "failed to pick overlay GL config");
            return Err(format!(
                "could not create the overlay OpenGL window: {error}"
            ));
        }
    };

    // Transparency depends entirely on the picked config carrying alpha and
    // the compositor honouring it, and the failure mode (opaque black) looks
    // identical to a dozen other bugs. Log what we actually got so a black
    // overlay can be diagnosed from a user's log file instead of guesswork.
    tracing::info!(
        alpha_size = gl_config.alpha_size(),
        supports_transparency = ?gl_config.supports_transparency(),
        srgb_capable = gl_config.srgb_capable(),
        num_samples = gl_config.num_samples(),
        api = ?gl_config.api(),
        "overlay GL config selected"
    );
    // Only the alpha channel is worth warning about; `supports_transparency`
    // is `Some(false)` on Windows even when compositing works.
    if gl_config.alpha_size() < 8 {
        tracing::warn!(
            alpha_size = gl_config.alpha_size(),
            "no alpha channel in the selected GL config; overlay will render opaque"
        );
    }

    let raw_handle = window.window_handle().ok().map(|handle| handle.as_raw());
    let context_attrs = ContextAttributesBuilder::new()
        .with_context_api(glutin::context::ContextApi::OpenGl(Some(Version::new(
            3, 3,
        ))))
        .build(raw_handle);
    let fallback = ContextAttributesBuilder::new()
        .with_context_api(glutin::context::ContextApi::Gles(None))
        .build(raw_handle);
    let gl_display = gl_config.display();
    let not_current_result = unsafe {
        gl_display
            .create_context(&gl_config, &context_attrs)
            .or_else(|primary_error| {
                gl_display
                    .create_context(&gl_config, &fallback)
                    .map_err(|fallback_error| {
                        tracing::error!(%primary_error, %fallback_error, "failed to create GL context");
                    })
            })
    };
    let Ok(not_current) = not_current_result else {
        return Err("could not create an OpenGL context for the overlay".to_owned());
    };

    let surface_attrs = match window.build_surface_attributes(Default::default()) {
        Ok(attrs) => attrs,
        Err(error) => {
            tracing::error!(%error, "failed to build surface attributes");
            return Err(format!("could not build the overlay GL surface: {error}"));
        }
    };
    let gl_surface = match unsafe { gl_display.create_window_surface(&gl_config, &surface_attrs) } {
        Ok(surface) => surface,
        Err(error) => {
            tracing::error!(%error, "failed to create window surface");
            return Err(format!("could not create the overlay GL surface: {error}"));
        }
    };
    let gl_context: PossiblyCurrentContext = match not_current.make_current(&gl_surface) {
        Ok(context) => context,
        Err(error) => {
            tracing::error!(%error, "failed to make GL context current");
            return Err(format!(
                "could not activate the overlay GL context: {error}"
            ));
        }
    };
    if let Err(error) = gl_surface.set_swap_interval(
        &gl_context,
        SwapInterval::Wait(NonZeroU32::new(1).expect("non-zero")),
    ) {
        tracing::warn!(%error, "failed to enable vsync");
    }
    let gl = unsafe {
        glow::Context::from_loader_function(|symbol| {
            let Ok(symbol_c) = std::ffi::CString::new(symbol.as_bytes()) else {
                return std::ptr::null();
            };
            gl_display.get_proc_address(symbol_c.as_c_str()) as *const _
        })
    };
    let painter = match EguiPainter::new(Arc::new(gl), "", None, true) {
        Ok(painter) => painter,
        Err(error) => {
            tracing::error!(%error, "failed to build egui glow painter");
            return Err(format!("could not create the overlay renderer: {error}"));
        }
    };
    // Every window gets a virgin context; see `Renderer::egui_ctx`.
    let egui_ctx = EguiContext::default();
    let egui_state = egui_winit::State::new(
        egui_ctx.clone(),
        ViewportId::ROOT,
        event_loop,
        Some(window.scale_factor() as f32),
        event_loop.system_theme(),
        Some(painter.max_texture_side()),
    );
    // Package the GL objects before the remaining fallible startup steps.
    // `gl` is declared after `window`, so every early return drops it (and
    // therefore the GLX surface) while the X11 window is still alive.
    let gl = GlResources {
        painter,
        surface: gl_surface,
        context: gl_context,
    };

    // Click-through via WM_NCHITTEST, deliberately *not*
    // `set_cursor_hittest(false)`: that sets `WS_EX_LAYERED` without ever
    // calling `SetLayeredWindowAttributes`, and a layered window with no
    // attributes composites as nothing at all. `enforce_overlay_styles` +
    // `arm_layered_attributes` set both halves themselves.
    if !install_hittest_subclass(&window) {
        return Err(
            "the overlay window could not be made click-through; refusing to show an input-blocking window"
                .to_owned(),
        );
    }
    // Arm blur-behind unconditionally here rather than through
    // `refresh_overlay_compositing`: winit armed it at `CreateWindowEx`, but
    // `create_window_surface` has since called `SetPixelFormat` on this HWND,
    // so the creation-time region cannot be assumed to still hold.
    enforce_overlay_styles(&window);
    apply_blur_behind(&window);
    #[cfg(target_os = "linux")]
    let x11 = X11Overlay::new(&window);
    #[cfg(target_os = "linux")]
    if x11.is_none() {
        tracing::warn!(
            "could not open a second X11 connection; the overlay may not stay above the game"
        );
    }
    let mut renderer = Renderer {
        gl,
        window,
        egui_ctx,
        egui_state,
        last_placement: None,
        reveal_frames: 0,
        #[cfg(target_os = "linux")]
        x11,
    };
    // Both buffers start uninitialized. The window is still hidden, so clear
    // them to fully transparent now — otherwise the moment it is shown the
    // compositor can present a garbage/black buffer for the frame or two
    // before the first real paint lands.
    renderer.clear_to_transparent();
    // `glReadPixels` stalls the pipeline, so only pay for it when the log line
    // it feeds will actually be emitted (developer mode).
    if tracing::enabled!(tracing::Level::DEBUG) {
        renderer.log_alpha_readback();
    }
    tracing::info!("egui overlay window initialized and click-through enabled");
    Ok(renderer)
}

impl Renderer {
    /// Re-raises the override-redirect X11 window while it is visible.
    #[cfg(target_os = "linux")]
    fn raise_x11(&self) {
        if self.window.is_visible().unwrap_or(false) {
            if let Some(x11) = self.x11.as_ref() {
                x11.raise();
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn raise_x11(&self) {}

    /// Presents fully transparent buffers. Used before the window is first
    /// shown and immediately after a resize, both of which hand the surface
    /// buffers whose contents are undefined — and undefined alpha composites
    /// as an opaque black rectangle over the game.
    fn clear_to_transparent(&mut self) {
        if self.gl.make_current().is_err() {
            return;
        }
        // Buffer initialisation is not a presented frame; waiting for vsync on
        // each of the three swaps can block the overlay thread for seconds on
        // XWayland (observed while resizing an override-redirect window).
        // Disable the wait for the clear only, then restore the normal frame
        // pacing so the event loop stays responsive and idle redraws stay
        // capped.
        let dont_wait = self
            .gl
            .surface
            .set_swap_interval(&self.gl.context, SwapInterval::DontWait)
            .is_ok();
        let size = self.window.inner_size();
        let dimensions = [size.width.max(1), size.height.max(1)];
        for _ in 0..SWAPCHAIN_DEPTH {
            self.gl.painter.clear(dimensions, [0.0, 0.0, 0.0, 0.0]);
            if let Err(error) = self.gl.surface.swap_buffers(&self.gl.context) {
                tracing::warn!(%error, "clear swap_buffers failed");
                break;
            }
        }
        if dont_wait {
            let _ = self.gl.surface.set_swap_interval(
                &self.gl.context,
                SwapInterval::Wait(NonZeroU32::new(1).expect("non-zero")),
            );
        }
    }

    /// Reads one pixel back after a fully-transparent clear, to separate the
    /// two causes of an opaque overlay that otherwise look identical.
    ///
    /// `a = 0` means GL is writing the alpha we asked for and the fault is
    /// downstream, in whether the window is composited at all — check
    /// [`FLIP_EVASION_PADDING`] and the extended styles. `a = 255` means the
    /// drawable silently has no working alpha channel despite the config
    /// advertising `alpha_size = 8`, and no window-level fix will help.
    fn log_alpha_readback(&self) {
        use glow::HasContext as _;

        let mut pixel = [0_u8; 4];
        // SAFETY: the context is current (checked by the caller), and the
        // destination slice is exactly the 1x1 RGBA8 the call is given.
        unsafe {
            self.gl.painter.gl().read_pixels(
                0,
                0,
                1,
                1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixel)),
            );
        }
        tracing::debug!(
            r = pixel[0],
            g = pixel[1],
            b = pixel[2],
            a = pixel[3],
            "overlay framebuffer readback after transparent clear"
        );
    }

    /// Re-applies position and size, skipping the syscalls when the placement
    /// is unchanged — winit answers `request_inner_size` with a `Resized`
    /// event, so an unconditional call would loop needlessly.
    ///
    /// Both dimensions carry [`FLIP_EVASION_PADDING`]; see there for why.
    fn apply_placement(&mut self, placement: &PixelRect) {
        if self.last_placement.as_ref() == Some(placement) {
            return;
        }
        self.window
            .set_outer_position(PhysicalPosition::new(placement.x, placement.y));
        let _ = self.window.request_inner_size(PhysicalSize::new(
            placement.width.max(1) + FLIP_EVASION_PADDING,
            placement.height.max(1) + FLIP_EVASION_PADDING,
        ));
        self.last_placement = Some(*placement);
    }
}
