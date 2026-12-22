//! Lightweight, pipe-independent diagnostics. Appends timestamped lines to
//! `%TEMP%\gr_hook_runtime_<pid>_diag.log` so failures on the subtitle path can be observed
//! even when the pipe itself is the thing misbehaving (the normal `HookMessage::Log` channel
//! can't report a broken pipe). Best-effort: any I/O error is ignored.

use std::fs::OpenOptions;
use std::io::Write;

use windows_sys::Win32::System::Threading::GetCurrentProcessId;

/// Append one line to the per-process diagnostic log.
pub(crate) fn diag(message: &str) {
    let pid = unsafe { GetCurrentProcessId() };
    let path = std::env::temp_dir().join(format!("gr_hook_runtime_{pid}_diag.log"));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
