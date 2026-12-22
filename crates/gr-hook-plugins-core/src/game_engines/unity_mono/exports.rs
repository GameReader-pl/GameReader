//! Locating the game's Mono runtime module and its exports (Windows only).
//!
//! The plugin lives in the game process, so this is a plain `GetModuleHandleW` +
//! `GetProcAddress`: no remote reads, no loading — a runtime that is not mapped yet is
//! reported as not found so the runtime's install ladder retries.

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

/// Module names Unity uses for its embedded Mono, newest first: MonoBleedingEdge, then the
/// legacy "Mono 2.x" runtime.
pub(crate) const MONO_MODULES: &[&str] = &["mono-2.0-bdwgc.dll", "mono.dll"];

/// Find the loaded Mono module and return an export lookup over it plus its file name.
pub(crate) fn find_mono_module() -> Option<(impl Fn(&str) -> Option<usize>, &'static str)> {
    MONO_MODULES.iter().find_map(|&name| {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 module name.
        let module = unsafe { GetModuleHandleW(wide.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let lookup = move |export: &str| {
            let symbol: Vec<u8> = export.bytes().chain([0]).collect();
            // SAFETY: `module` stays mapped for the process lifetime (the game owns it) and
            // `symbol` is a NUL-terminated export name.
            unsafe { GetProcAddress(module, symbol.as_ptr()) }.map(|f| f as usize)
        };
        Some((lookup, name))
    })
}
