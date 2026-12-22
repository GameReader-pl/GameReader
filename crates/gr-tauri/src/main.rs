// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// mimalloc returns freed pages to the OS far more readily than the default
// Windows heap, so idle RSS falls back toward baseline after a session stops.
// `stop_session` additionally calls `mi_collect(true)` to force the return
// immediately rather than waiting for mimalloc's background purge.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Keeps WebKitGTK's GPU buffers out of the long-lived web process on Linux.
///
/// The DMA-BUF renderer maps compositor/GPU buffers into every web process.
/// With the main window parked on `about:blank` for a whole OCR session, those
/// buffers stay resident even though nothing is being painted. The shared
/// memory renderer keeps the UI functional but avoids that per-process mapping:
/// a matched Wayland Flatpak run measured the page-less web process at 120 MiB
/// PSS instead of 162 MiB, and the whole tree at 477 MiB instead of 532 MiB.
///
/// This only selects WebKit's software buffer path. It does not touch the
/// sandbox, process lifetime, site isolation, or any security setting, and an
/// explicit user value (including `0`) is left untouched.
#[cfg(target_os = "linux")]
fn configure_linux_webkit() {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // Top of `main`: Tauri has not started a thread or created a webview, so
        // no concurrent environment reader exists (the 2024 edition would make
        // this call `unsafe`; this crate is edition 2021).
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    configure_linux_webkit();
    gr_tauri_lib::run()
}
