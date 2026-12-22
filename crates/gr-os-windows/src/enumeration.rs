//! Win32 enumeration for monitors and windows. The picker and capture facade
//! use these APIs directly.

#![allow(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::time::Instant;

use gr_core::{CaptureTarget, CaptureTargetInfo, MonitorInfo, PixelRect, WindowInfo};
use tracing::debug;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_APP, DWM_CLOAKED_INHERITED,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, ENUM_CURRENT_SETTINGS, HDC,
    HMONITOR, MONITORINFOEXW,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::ProcessStatus::{GetModuleBaseNameW, GetModuleFileNameExW};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowExW, GetAncestor, GetClassNameW, GetDesktopWindow,
    GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE,
    WINDOWPLACEMENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use crate::engine_window_dims as win32_window_dims;
use crate::gpu_capture::geometry::monitor_geometry;
use crate::gpu_capture::{resolve_monitor, MonitorGeometry};
use crate::CaptureError;

/// Minimum window size the picker considers a plausible capture target. Filters
/// out tiny helper / proxy windows the shell and most apps create (drag-image
/// proxies, IME candidates, tray flyouts, 16x16 layout helpers, etc.) — those
/// are never a real capture target and each one costs a wasted `capture_image`
/// + encode in the thumbnail batch if left in.
pub const MIN_WINDOW_WIDTH: u32 = 640;
pub const MIN_WINDOW_HEIGHT: u32 = 480;

/// Class of the hosting frame every UWP app window is wrapped in.
const UWP_FRAME_CLASS: &str = "ApplicationFrameWindow";

/// Input-sink child every UWP frame hosts. `EnumWindows` stops listing a UWP
/// frame while it is in fullscreen (Windows 8+ enumerates only top-level windows
/// of desktop apps), but this child stays reachable from the desktop's child
/// tree and `GA_ROOTOWNER` resolves it back to the frame; see
/// [`collect_fullscreen_uwp_frames`].
const UWP_FRAME_INPUT_SINK_CLASS: &str = "ApplicationFrameInputSinkWindow";

/// Hard bound on the class-scoped `FindWindowExW` scan. A desktop has a
/// handful of UWP frames, never hundreds; the cap only exists because the call
/// walks a live window list that another process could keep changing.
const MAX_UWP_FRAME_SCAN: usize = 512;

/// Windows 10/11 shell / system-experience processes that are never a
/// meaningful capture target for a game/app-recording session. Matched
/// case-insensitively against the locale-independent `process_exe_basename`,
/// so non-English Windows installs keep matching.
const SKIPPED_PROCESS_NAMES: &[&str] = &[
    "explorer.exe",
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "shellhost.exe",
    "textinputhost.exe",
    "screenclippinghost.exe",
    "lockapp.exe",
    "widgets.exe",
    "peopleexperiencehost.exe",
];

/// Process id that owns `hwnd`, or `None` on failure.
pub fn process_id_for_window(hwnd: u64) -> Option<u32> {
    // SAFETY: GetWindowThreadProcessId is a Win32 call through the windows
    // crate wrapper; it writes the owning pid and never dereferences beyond
    // the provided pointer.
    unsafe {
        let mut pid: u32 = 0;
        let thread = GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
        if thread == 0 || pid == 0 {
            None
        } else {
            Some(pid)
        }
    }
}

/// Best-effort exe basename (e.g. `"RDR2.exe"`) of the process that owns the
/// window `hwnd`. Returns `None` on any failure.
pub fn process_name_for_window(hwnd: u64) -> Option<String> {
    process_exe_basename(process_id_for_window(hwnd)?)
}

fn process_exe_basename(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess / GetModuleBaseNameW are Win32 calls through the
    // windows crate's checked wrappers; the handle is unconditionally closed
    // on every path (no early return between open and close).
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
        .ok()?;
        let mut buf = [0u16; MAX_PATH as usize];
        let len = GetModuleBaseNameW(handle, None, &mut buf);
        let name = (len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]));
        let _ = CloseHandle(handle);
        name
    }
}

fn process_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; MAX_PATH as usize];
        let len = GetModuleFileNameExW(Some(handle), None, &mut buf);
        let path = (len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]));
        let _ = CloseHandle(handle);
        path
    }
}

fn process_exe_basename_from_path(path: &str) -> Option<String> {
    path.rsplit(['\\', '/'])
        .find(|name| !name.is_empty())
        .map(ToOwned::to_owned)
}

fn version_resource_app_name(path: &str) -> Option<String> {
    let path_wide = path
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    let translation_key = "\\VarFileInfo\\Translation"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    let keys = [
        "FileDescription",
        "ProductName",
        "ProductShortName",
        "InternalName",
        "OriginalFilename",
    ];

    unsafe {
        let info_size = GetFileVersionInfoSizeW(PCWSTR(path_wide.as_ptr()), None);
        if info_size == 0 {
            return None;
        }
        let mut info = vec![0u8; info_size as usize];
        GetFileVersionInfoW(
            PCWSTR(path_wide.as_ptr()),
            None,
            info_size,
            info.as_mut_ptr().cast(),
        )
        .ok()?;

        let mut translation_ptr: *mut c_void = null_mut();
        let mut translation_len = 0u32;
        let translations = if VerQueryValueW(
            info.as_ptr().cast(),
            PCWSTR(translation_key.as_ptr()),
            &mut translation_ptr,
            &mut translation_len,
        )
        .as_bool()
            && !translation_ptr.is_null()
        {
            let words = std::slice::from_raw_parts(
                translation_ptr.cast::<u16>(),
                translation_len as usize / size_of::<u16>(),
            );
            words
                .as_chunks::<2>()
                .0
                .iter()
                .map(|translation| (translation[0], translation[1]))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        for key in keys {
            for &(language, code_page) in &translations {
                let query_key =
                    format!("\\StringFileInfo\\{:04x}{:04x}\\{key}", language, code_page);
                let query_key_wide = query_key
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect::<Vec<u16>>();
                let mut value_ptr: *mut c_void = null_mut();
                let mut value_len = 0u32;
                if !VerQueryValueW(
                    info.as_ptr().cast(),
                    PCWSTR(query_key_wide.as_ptr()),
                    &mut value_ptr,
                    &mut value_len,
                )
                .as_bool()
                    || value_ptr.is_null()
                    || value_len == 0
                {
                    continue;
                }
                let value = std::slice::from_raw_parts(value_ptr.cast::<u16>(), value_len as usize);
                let value = String::from_utf16_lossy(
                    &value[..value
                        .iter()
                        .position(|character| *character == 0)
                        .unwrap_or(value.len())],
                );
                let value = value.trim();
                if !value.is_empty() {
                    return Some(value.to_owned());
                }
            }
        }
    }

    None
}

/// Everything `list_window_infos` needs to know about a window's owning process, resolved
/// with a single pass of process probes. Cached per pid: `OpenProcess` +
/// `GetModuleFileNameExW` + the version-resource read cost 0.3–3.5 ms cold, and a picker
/// refresh sees many windows per process.
struct ProcInfo {
    skipped: bool,
    app_name: String,
}

fn proc_info(pid: u32) -> ProcInfo {
    // One `process_exe_path` probe feeds both answers: the skip list matches on the
    // basename, which `process_exe_basename_from_path` derives with zero extra syscalls,
    // and the app name is the exe's version resource with that basename as fallback.
    let path = process_exe_path(pid);
    let basename = path
        .as_deref()
        .and_then(process_exe_basename_from_path)
        .or_else(|| process_exe_basename(pid));
    let skipped = basename.as_deref().is_some_and(|name| {
        SKIPPED_PROCESS_NAMES
            .iter()
            .any(|skipped| name.eq_ignore_ascii_case(skipped))
    });
    let app_name = path
        .as_deref()
        .and_then(version_resource_app_name)
        .or(basename)
        .unwrap_or_default();
    ProcInfo { skipped, app_name }
}

fn rect_width(rect: RECT) -> u32 {
    i64::from(rect.right)
        .saturating_sub(i64::from(rect.left))
        .clamp(1, i64::from(u32::MAX)) as u32
}

fn rect_height(rect: RECT) -> u32 {
    i64::from(rect.bottom)
        .saturating_sub(i64::from(rect.top))
        .clamp(1, i64::from(u32::MAX)) as u32
}

fn wide_slice_trim(buf: &[u16]) -> String {
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn monitor_name(hmonitor: HMONITOR, fallback_index: usize) -> String {
    let mut info = MONITORINFOEXW {
        monitorInfo: windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        szDevice: [0; 32],
    };
    // SAFETY: info.cbSize is initialized and GetMonitorInfoW writes szDevice
    // when given a MONITORINFO-compatible pointer.
    let ok = unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) }.as_bool();
    if !ok {
        return format!("Monitor {}", fallback_index + 1);
    }
    let name = wide_slice_trim(&info.szDevice);
    if name.is_empty() {
        return format!("Monitor {}", fallback_index + 1);
    }
    if name.starts_with("\\\\.\\DISPLAY") {
        let mut devmode: windows::Win32::Graphics::Gdi::DEVMODEW = unsafe { zeroed() };
        devmode.dmSize = size_of::<windows::Win32::Graphics::Gdi::DEVMODEW>() as u16;
        let wide_name = name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>();
        // SAFETY: EnumDisplaySettingsW is called with valid input pointers.
        let ok = unsafe {
            EnumDisplaySettingsW(
                PCWSTR(wide_name.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut devmode,
            )
        };
        if ok.as_bool() {
            let dm_name = wide_slice_trim(&devmode.dmDeviceName);
            if !dm_name.is_empty() {
                return dm_name;
            }
        }
    }
    name
}

fn build_monitor_info(
    handle: HMONITOR,
    is_primary: bool,
    geometry: MonitorGeometry,
    fallback_index: usize,
) -> MonitorInfo {
    let id = handle.0 as u32;
    let name = monitor_name(handle, fallback_index);
    MonitorInfo {
        id,
        name,
        width: geometry.width,
        height: geometry.height,
        is_primary,
    }
}

pub fn list_monitor_infos() -> Result<Vec<MonitorInfo>, CaptureError> {
    // The callback pushes the final `MonitorInfo` directly into `out` rather
    // than filling an intermediate `(HMONITOR, MonitorGeometry, bool)` tuple
    // that the caller then maps again — one allocation, one traversal.
    struct CallbackCtx {
        out: Vec<MonitorInfo>,
        fallback_index: usize,
    }
    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        // SAFETY: `data` points to the context for the duration of EnumDisplayMonitors.
        let ctx = unsafe { &mut *(data.0 as *mut CallbackCtx) };
        if let Ok(geom) = monitor_geometry(monitor) {
            ctx.out.push(build_monitor_info(
                monitor,
                geom.is_primary,
                geom,
                ctx.fallback_index,
            ));
            ctx.fallback_index += 1;
        }
        BOOL(1)
    }
    let mut ctx = CallbackCtx {
        out: Vec::with_capacity(4),
        fallback_index: 0,
    };
    // SAFETY: callback + context pointer remain valid for this synchronous call.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM((&mut ctx as *mut CallbackCtx) as isize),
        )
    };
    if !ok.as_bool() {
        return Err(CaptureError::Os("EnumDisplayMonitors failed".to_owned()));
    }
    Ok(ctx.out)
}

struct WindowRaw {
    hwnd: HWND,
    title: String,
    pid: u32,
    rect: Option<RECT>,
    minimized: bool,
}

/// Rect to size-gate and report a window by.
///
/// A minimized window is still a perfectly good session target — the user may well have the
/// game tucked away while setting the session up — but `GetWindowRect` reports the iconic
/// placeholder for one: a 160x160 box parked at (-32000, -32000). That is below
/// `MIN_WINDOW_WIDTH`/`HEIGHT`, so gating on it silently dropped every minimized game from
/// the picker. `GetWindowPlacement::rcNormalPosition` holds the size the window will have
/// again once restored, which is the one worth filtering and displaying.
fn window_bounds(hwnd: HWND, minimized: bool) -> Option<RECT> {
    if minimized {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: `placement.length` is initialized as the API requires and the pointer is
        // valid writable storage.
        return unsafe { GetWindowPlacement(hwnd, &mut placement) }
            .ok()
            .map(|()| placement.rcNormalPosition);
    }
    let mut rect: RECT = unsafe { zeroed() };
    // SAFETY: `rect` is valid writable storage for the duration of the call.
    unsafe { GetWindowRect(hwnd, &mut rect) }
        .ok()
        .map(|()| rect)
}

/// Class name of `hwnd`, or `None` when the window cannot be queried. The
/// longest class in the picker path is `ApplicationFrameInputSinkWindow`
/// (31 UTF-16 units), so 64 is comfortably above every name this code matches.
fn window_class(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 64];
    // SAFETY: `buf` is valid writable storage and `hwnd` is only queried.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    (len > 0).then(|| wide_slice_trim(&buf[..len as usize]))
}

/// DWM cloak flags for `hwnd`; `0` when DWM cannot answer (e.g. DWM disabled).
fn window_cloak(hwnd: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    // SAFETY: `cloaked` is valid writable storage for a u32 attribute.
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    cloaked
}

/// Window facts every picker row needs, independent of how the HWND was found.
fn window_raw(hwnd: HWND) -> Option<WindowRaw> {
    let mut pid: u32 = 0;
    // SAFETY: `pid` is valid writable storage and `hwnd` is only queried.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if thread == 0 || pid == 0 {
        return None;
    }
    // A window with no title (common for borderless/fullscreen games that never
    // call SetWindowText) is still a plausible capture target — kept with an
    // empty title here; `list_window_infos` fills in a display label.
    let len = unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buf = vec![0u16; len + 1];
    let _ = unsafe { GetWindowTextW(hwnd, &mut buf) };
    let title = wide_slice_trim(&buf);
    let minimized = unsafe { IsIconic(hwnd) }.as_bool();
    Some(WindowRaw {
        hwnd,
        title,
        pid,
        rect: window_bounds(hwnd, minimized),
        minimized,
    })
}

/// The shape of a fullscreen UWP frame, kept pure so every filter combination
/// can be unit-tested without Win32 handles.
///
/// A fullscreen UWP frame is topmost and visible, but it is not a tool window
/// and does not opt out of activation. Shell-only cloaking is deliberately
/// accepted: Windows reports `DWM_CLOAKED_SHELL` for a fullscreen UWP frame
/// (Photos is the documented example), and the existing picker has always
/// admitted shell-cloaked windows so inactive virtual desktop targets remain
/// selectable. App/inherited cloaks still reject suspended and hidden frames.
fn fullscreen_uwp_frame_shape(
    class_name: &str,
    visible: bool,
    cloaked: u32,
    ex_style: isize,
    is_root: bool,
) -> bool {
    class_name == UWP_FRAME_CLASS
        && visible
        && is_root
        && ex_style & WS_EX_TOPMOST.0 as isize != 0
        && ex_style & WS_EX_NOACTIVATE.0 as isize == 0
        && ex_style & WS_EX_TOOLWINDOW.0 as isize == 0
        && cloaked & (DWM_CLOAKED_APP | DWM_CLOAKED_INHERITED) == 0
}

fn is_fullscreen_uwp_frame(hwnd: HWND) -> bool {
    let Some(class_name) = window_class(hwnd) else {
        return false;
    };
    // SAFETY: `hwnd` is only queried for state; no ownership is transferred.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let cloaked = window_cloak(hwnd);
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let is_root = !root.0.is_null() && root == hwnd;
    fullscreen_uwp_frame_shape(&class_name, visible, cloaked, ex_style, is_root)
}

#[derive(Debug, Default, Clone, Copy)]
struct FullscreenUwpScan {
    input_sinks: usize,
    candidates: usize,
    duplicates: usize,
    rejected: usize,
    added: usize,
}

/// Recovers UWP frames that [`EnumWindows`] omits while they are fullscreen.
///
/// Microsoft documents that `EnumWindows` enumerates only top-level windows of
/// desktop apps on Windows 8+, and field reports show a fullscreen UWP frame
/// (for example Photos, or the Xbox app hosted by `ApplicationFrameHost`) is
/// absent from that list while its window keeps a live HWND. Two documented
/// Win32 workarounds are used here because they reach the frame by different
/// routes: `FindWindowExW` searches the desktop's direct child list by class,
/// while the frame's `ApplicationFrameInputSinkWindow` child stays reachable
/// from the desktop child tree and `GA_ROOTOWNER` resolves it back to the frame.
/// Both candidate sets are deduplicated by HWND, then the same visibility,
/// style, cloak, root and process filters as the primary enumeration are
/// applied. The already-enumerated HWNDs in `seen` keep a windowed or maximized
/// UWP frame from appearing twice.
fn collect_fullscreen_uwp_frames(seen: &HashSet<usize>) -> (Vec<WindowRaw>, FullscreenUwpScan) {
    let mut frames = HashSet::new();
    let class = windows::core::w!("ApplicationFrameWindow");
    let mut after: Option<HWND> = None;
    for _ in 0..MAX_UWP_FRAME_SCAN {
        // SAFETY: `class` is a static nul-terminated wide literal, `after` is
        // the previous result and both handles are nullable API inputs.
        let frame = match unsafe { FindWindowExW(None, after, class, PCWSTR::null()) } {
            Ok(frame) => frame,
            Err(_) => break,
        };
        after = Some(frame);
        frames.insert(frame.0 as usize);
    }

    struct Ctx {
        frames: HashSet<usize>,
        input_sinks: usize,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points to the context for the duration of EnumChildWindows.
        let ctx = unsafe { &mut *(data.0 as *mut Ctx) };
        if window_class(hwnd).as_deref() != Some(UWP_FRAME_INPUT_SINK_CLASS) {
            return BOOL(1);
        }
        ctx.input_sinks += 1;
        let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
        if !root.0.is_null() {
            ctx.frames.insert(root.0 as usize);
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        frames,
        input_sinks: 0,
    };
    // SAFETY: EnumChildWindows invokes the callback synchronously with a valid
    // context pointer; GetDesktopWindow is a borrowed system handle.
    let _ = unsafe {
        EnumChildWindows(
            Some(GetDesktopWindow()),
            Some(enum_proc),
            LPARAM((&mut ctx as *mut Ctx) as isize),
        )
    };

    let mut scan = FullscreenUwpScan {
        input_sinks: ctx.input_sinks,
        candidates: ctx.frames.len(),
        ..Default::default()
    };
    let mut out = Vec::new();
    for key in ctx.frames {
        if seen.contains(&key) {
            scan.duplicates += 1;
            continue;
        }
        let frame = HWND(key as *mut c_void);
        if !is_fullscreen_uwp_frame(frame) {
            scan.rejected += 1;
            debug!(
                hwnd = key,
                cloaked = window_cloak(frame),
                "fullscreen UWP frame rejected by visibility/style filters"
            );
            continue;
        }
        let Some(raw) = window_raw(frame) else {
            scan.rejected += 1;
            continue;
        };
        out.push(raw);
    }
    scan.added = out.len();
    (out, scan)
}

fn collect_top_windows() -> Vec<WindowRaw> {
    struct Ctx(Vec<WindowRaw>);
    unsafe extern "system" fn enum_proc(hwnd: HWND, data: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(data.0 as *mut Ctx) };
        // Filter: must be visible.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        // Filter: skip WS_EX_TOOLWINDOW.
        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        if (ex_style & WS_EX_TOOLWINDOW.0 as isize) != 0 {
            return BOOL(1);
        }
        // Filter: skip self/inherited-cloaked (suspended UWP, etc.) windows only.
        // DWM_CLOAKED_SHELL alone means "not on the active virtual desktop", which is
        // not a reason to hide a window from the picker — the game may simply be
        // running on a different desktop than the app.
        if window_cloak(hwnd) & (DWM_CLOAKED_APP | DWM_CLOAKED_INHERITED) != 0 {
            return BOOL(1);
        }
        // Use the root ancestor so owner / dialog-relationship children don't
        // surface as separate picker rows.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        if root.0.is_null() || root != hwnd {
            return BOOL(1);
        }
        if let Some(raw) = window_raw(hwnd) {
            ctx.0.push(raw);
        }
        BOOL(1)
    }

    let mut ctx = Ctx(Vec::new());
    // SAFETY: EnumWindows invokes the callback synchronously with a valid context pointer.
    let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM((&mut ctx as *mut Ctx) as isize)) };
    ctx.0
}

pub fn list_window_infos() -> Result<Vec<WindowInfo>, CaptureError> {
    let list_start = Instant::now();
    let mut raw = collect_top_windows();
    let seen: HashSet<usize> = raw.iter().map(|window| window.hwnd.0 as usize).collect();
    let (supplemental, uwp_scan) = collect_fullscreen_uwp_frames(&seen);
    let raw_count = raw.len();
    raw.extend(supplemental);
    let mut out = Vec::with_capacity(raw.len());
    let mut proc_cache: HashMap<u32, ProcInfo> = HashMap::with_capacity(raw.len());
    let mut empty_title = 0usize;
    let mut dropped_no_rect = 0usize;
    let mut dropped_too_small = 0usize;
    let mut dropped_skipped_process = 0usize;
    for w in raw {
        // No bounds means the window is already gone (`GetWindowRect` only fails on a dead
        // hwnd, and the engine's resolver is the same call so it cannot recover one either).
        // Drop it rather than admit an unmeasurable row that skips the size filter and still
        // costs a `capture_image` + encode in the thumbnail batch.
        let Some(rect) = w.rect else {
            dropped_no_rect += 1;
            continue;
        };
        let geometry = PixelRect {
            x: rect.left,
            y: rect.top,
            width: rect_width(rect),
            height: rect_height(rect),
        };
        if geometry.width < MIN_WINDOW_WIDTH || geometry.height < MIN_WINDOW_HEIGHT {
            dropped_too_small += 1;
            continue;
        }

        let pid = w.pid;
        let info = proc_cache.entry(pid).or_insert_with(|| proc_info(pid));
        if info.skipped {
            dropped_skipped_process += 1;
            continue;
        }
        if w.title.is_empty() {
            empty_title += 1;
        }

        out.push(WindowInfo {
            hwnd: w.hwnd.0 as u64,
            // Left exactly as Windows reports it, empty included: this feeds
            // `CaptureTarget::Window { title }`, which re-identifies the window after a
            // re-create event, so a synthesized label would corrupt a domain value. The
            // frontend's `windowLabel()` owns what an untitled window *displays* as.
            title: w.title,
            app_name: info.app_name.clone(),
            pid,
            geometry: Some(geometry),
            minimized: w.minimized,
        });
    }
    debug!(
        raw_count,
        uwp_input_sinks = uwp_scan.input_sinks,
        uwp_candidates = uwp_scan.candidates,
        uwp_duplicates = uwp_scan.duplicates,
        uwp_rejected = uwp_scan.rejected,
        uwp_added = uwp_scan.added,
        empty_title,
        dropped_no_rect,
        dropped_too_small,
        dropped_skipped_process,
        minimized = out.iter().filter(|w| w.minimized).count(),
        returned = out.len(),
        unique_processes = proc_cache.len(),
        total_ms = list_start.elapsed().as_secs_f64() * 1_000.0,
        "list_window_infos"
    );
    Ok(out)
}

pub fn target_info(target: &CaptureTarget) -> Result<CaptureTargetInfo, CaptureError> {
    match target {
        CaptureTarget::Primary => {
            let monitor = resolve_monitor(None).map_err(CaptureError::Os)?;
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width: monitor.width,
                height: monitor.height,
            })
        }
        CaptureTarget::Monitor { id } => {
            let monitor = resolve_monitor(Some(*id)).map_err(CaptureError::Os)?;
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width: monitor.width,
                height: monitor.height,
            })
        }
        CaptureTarget::Window { hwnd, .. } => {
            let (width, height) = win32_window_dims(*hwnd).ok_or_else(|| {
                CaptureError::Os("capture window is no longer available".to_owned())
            })?;
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width,
                height,
            })
        }
        CaptureTarget::Device { id, name } => {
            // Opens the device when nothing holds it yet, so a session start
            // surfaces "in use" / "no picture" before the OCR loop runs.
            let (width, height) =
                crate::video_device::frame_dims(id, name).map_err(CaptureError::Os)?;
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width,
                height,
            })
        }
        CaptureTarget::Portal { .. } => Err(CaptureError::Os(
            "portal capture targets are Linux-only".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use windows::Win32::Foundation::{LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::DWM_CLOAKED_SHELL;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, ShowWindow,
        UnregisterClassW, SW_SHOW, WINDOW_EX_STYLE, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW,
        WS_VISIBLE,
    };

    use super::*;

    /// Window classes are process-global, so the Win32 fixtures that register
    /// `ApplicationFrameWindow` must not run concurrently with each other.
    static FIXTURE_LOCK: Mutex<()> = Mutex::new(());

    unsafe extern "system" fn fixture_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: forwarding the message unchanged to the default handler.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    #[test]
    fn rect_dimensions_are_non_negative_and_clamped() {
        let r = RECT {
            left: 10,
            top: 20,
            right: 410,
            bottom: 320,
        };
        assert_eq!(rect_width(r), 400);
        assert_eq!(rect_height(r), 300);
    }

    #[test]
    fn rect_dimensions_inverted_floors_at_one() {
        let r = RECT {
            left: 100,
            top: 100,
            right: 50,
            bottom: 50,
        };
        assert_eq!(rect_width(r), 1);
        assert_eq!(rect_height(r), 1);
    }

    #[test]
    fn skipped_process_match_is_case_insensitive() {
        assert!(SKIPPED_PROCESS_NAMES
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Explorer.EXE")));
    }

    #[test]
    fn fullscreen_uwp_shape_accepts_a_topmost_visible_root_frame() {
        let topmost = WS_EX_TOPMOST.0 as isize;
        assert!(fullscreen_uwp_frame_shape(
            UWP_FRAME_CLASS,
            true,
            0,
            topmost,
            true
        ));
        // Fullscreen UWP frames are reported as shell-cloaked (Photos is the
        // documented case); the picker already admits shell-only cloaks.
        assert!(fullscreen_uwp_frame_shape(
            UWP_FRAME_CLASS,
            true,
            DWM_CLOAKED_SHELL,
            topmost,
            true
        ));
    }

    #[test]
    fn fullscreen_uwp_shape_rejects_hidden_suspended_and_helper_frames() {
        let topmost = WS_EX_TOPMOST.0 as isize;
        let toolwindow = topmost | WS_EX_TOOLWINDOW.0 as isize;
        let noactivate = topmost | WS_EX_NOACTIVATE.0 as isize;
        for (visible, cloaked, ex_style, is_root, class) in [
            // Hidden.
            (false, 0, topmost, true, UWP_FRAME_CLASS),
            // Suspended / app-cloaked, and cloak inherited from the owner.
            (true, DWM_CLOAKED_APP, topmost, true, UWP_FRAME_CLASS),
            (true, DWM_CLOAKED_INHERITED, topmost, true, UWP_FRAME_CLASS),
            // Not topmost, a tool window, or explicitly non-activating.
            (true, 0, 0, true, UWP_FRAME_CLASS),
            (true, 0, toolwindow, true, UWP_FRAME_CLASS),
            (true, 0, noactivate, true, UWP_FRAME_CLASS),
            // A child / owner-relationship window is not a picker row.
            (true, 0, topmost, false, UWP_FRAME_CLASS),
            // A non-UWP class that happens to look otherwise identical.
            (true, 0, topmost, true, "GameReaderVux155PlainWindow"),
        ] {
            assert!(
                !fullscreen_uwp_frame_shape(class, visible, cloaked, ex_style, is_root),
                "unexpectedly accepted {class} (visible={visible}, cloaked={cloaked:#x}, \
                 ex_style={ex_style:#x}, root={is_root})"
            );
        }
    }

    /// Reproducible Win32 fixture for the fallback path: a topmost
    /// `ApplicationFrameWindow` hosting an `ApplicationFrameInputSinkWindow`
    /// must be recovered through `GA_ROOTOWNER`, and the `seen` set must
    /// suppress the duplicate row that the normal `EnumWindows` pass already
    /// contributed in windowed mode.
    #[test]
    fn supplemental_scan_finds_then_deduplicates_a_uwp_frame() {
        let _fixture = FIXTURE_LOCK.lock().unwrap();
        let _frame_class = TestClass::new(windows::core::w!("ApplicationFrameWindow"));
        let _sink_class = TestClass::new(windows::core::w!("ApplicationFrameInputSinkWindow"));
        let frame = TestWindow::new(
            windows::core::w!("ApplicationFrameWindow"),
            windows::core::w!("GameReader VUX-155 fixture"),
            WS_EX_TOPMOST,
        );
        let _sink = TestChild::new(frame.0);

        let (found, scan) = collect_fullscreen_uwp_frames(&HashSet::new());
        assert!(
            found.iter().any(|window| window.hwnd == frame.0),
            "fixture frame missing from supplemental scan: {scan:?}"
        );

        let seen = HashSet::from([frame.0 .0 as usize]);
        let (deduplicated, scan) = collect_fullscreen_uwp_frames(&seen);
        assert!(
            !deduplicated.iter().any(|window| window.hwnd == frame.0),
            "already-enumerated fixture frame was returned twice: {scan:?}"
        );
        assert!(scan.duplicates >= 1);
    }

    #[test]
    fn supplemental_scan_rejects_a_non_topmost_or_toolwindow_frame() {
        let _fixture = FIXTURE_LOCK.lock().unwrap();
        let _frame_class = TestClass::new(windows::core::w!("ApplicationFrameWindow"));
        let _sink_class = TestClass::new(windows::core::w!("ApplicationFrameInputSinkWindow"));
        let plain = TestWindow::new(
            windows::core::w!("ApplicationFrameWindow"),
            windows::core::w!("GameReader VUX-155 non-topmost fixture"),
            WINDOW_EX_STYLE(0),
        );
        let _plain_sink = TestChild::new(plain.0);
        let tool = TestWindow::new(
            windows::core::w!("ApplicationFrameWindow"),
            windows::core::w!("GameReader VUX-155 toolwindow fixture"),
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        );
        let _tool_sink = TestChild::new(tool.0);

        let (found, scan) = collect_fullscreen_uwp_frames(&HashSet::new());
        assert!(
            !found
                .iter()
                .any(|window| window.hwnd == plain.0 || window.hwnd == tool.0),
            "helper frame leaked into the picker rows: {scan:?}"
        );
    }

    struct TestClass(PCWSTR);

    impl TestClass {
        fn new(name: PCWSTR) -> Self {
            let class = WNDCLASSW {
                lpfnWndProc: Some(fixture_wnd_proc),
                lpszClassName: name,
                ..Default::default()
            };
            // SAFETY: `class` is fully initialized and valid for the call.
            let atom = unsafe { RegisterClassW(&class) };
            assert_ne!(atom, 0, "RegisterClassW failed for the test fixture");
            Self(name)
        }
    }

    impl Drop for TestClass {
        fn drop(&mut self) {
            // SAFETY: the class was registered by `new` and no fixture window
            // outlives this guard (window guards are declared after it).
            let _ = unsafe { UnregisterClassW(self.0, None) };
        }
    }

    struct TestWindow(HWND);

    impl TestWindow {
        fn new(class: PCWSTR, title: PCWSTR, ex_style: WINDOW_EX_STYLE) -> Self {
            // SAFETY: both strings are static nul-terminated wide literals;
            // the remaining arguments are optional handles/menu/param.
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    class,
                    title,
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    800,
                    600,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("CreateWindowExW failed for the test fixture");
            // SAFETY: `hwnd` is a live window created above.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
            Self(hwnd)
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this guard and destroyed once.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    struct TestChild(HWND);

    impl TestChild {
        fn new(parent: HWND) -> Self {
            // SAFETY: the class is registered by the sibling guard and the
            // parent is a live top-level window created by `TestWindow`.
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    windows::core::w!("ApplicationFrameInputSinkWindow"),
                    windows::core::w!(""),
                    WS_CHILD | WS_VISIBLE,
                    0,
                    0,
                    100,
                    100,
                    Some(parent),
                    None,
                    None,
                    None,
                )
            }
            .expect("CreateWindowExW failed for the input-sink fixture");
            Self(hwnd)
        }
    }

    impl Drop for TestChild {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this guard and destroyed once.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
}
