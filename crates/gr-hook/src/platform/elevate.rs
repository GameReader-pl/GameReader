//! Launching the injector through UAC, for games that run as administrator.
//!
//! `ShellExecuteExW` with the `runas` verb is the only way to raise a child's integrity level
//! from an unelevated parent. It cannot redirect stdio, so the child's **exit code** is the
//! entire result channel — which is why the injector's outcomes are typed constants in
//! `gr_hook_ipc` rather than printed text.

use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// Keep the child's process handle so we can wait on it.
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
/// Run the shell call synchronously — we have no message pump on this thread.
const SEE_MASK_NOASYNC: u32 = 0x0000_0100;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_CANCELLED: u32 = 1223;

/// Run `exe` elevated with `args`, wait for it, and return its exit code.
///
/// Blocking (`ShellExecuteExW` + `WaitForSingleObject`) — call it from `spawn_blocking`.
pub fn run_elevated(exe: &Path, args: &str) -> Result<i32, String> {
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let parameters = wide(args);
    let directory = exe
        .parent()
        .map(|dir| wide(&dir.to_string_lossy()))
        .unwrap_or_else(|| vec![0]);

    // SAFETY: every pointer field points at a NUL-terminated buffer that outlives the call,
    // `cbSize` is set, and the returned process handle is closed below.
    let mut info: SHELLEXECUTEINFOW = unsafe { core::mem::zeroed() };
    info.cbSize = core::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.lpDirectory = directory.as_ptr();
    info.nShow = SW_HIDE;

    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(describe_launch_failure(unsafe { GetLastError() }));
    }
    if info.hProcess.is_null() {
        return Err(format!(
            "the elevated injector `{}` started but Windows returned no process handle",
            exe.display()
        ));
    }

    // SAFETY: `hProcess` is a live process handle owned by us (SEE_MASK_NOCLOSEPROCESS).
    unsafe {
        let wait = WaitForSingleObject(info.hProcess, INFINITE);
        let mut code: u32 = 0;
        let got_code = GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);

        if wait != WAIT_OBJECT_0 {
            return Err("waiting for the elevated injector failed".to_owned());
        }
        if got_code == 0 {
            return Err("could not read the elevated injector's exit code".to_owned());
        }
        Ok(code as i32)
    }
}

/// Turn a `ShellExecuteExW` failure into something the user can act on — these surface
/// verbatim in the session error toast.
fn describe_launch_failure(error: u32) -> String {
    match error {
        ERROR_CANCELLED => "the Windows elevation prompt was declined — this game runs as \
             administrator, so GameReader needs administrator rights to hook it"
            .to_owned(),
        ERROR_ACCESS_DENIED => "this game runs as administrator but GameReader does not, and \
             UAC elevation is unavailable — close GameReader, right-click it, choose 'Run as \
             administrator', and try again"
            .to_owned(),
        other => format!(
            "could not start the injector with administrator rights (error {other}) — try \
             running GameReader as administrator"
        ),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(core::iter::once(0)).collect()
}
