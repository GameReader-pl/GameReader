//! Named-pipe client: the in-game runtime connects to the host's duplex pipe server. It
//! first reads the host's [`HookMessage::Init`] line (which plugin to load), then streams
//! newline-delimited [`HookMessage`]s (subtitles, logs, status) back to it.
//!
//! One `PipeClient` outlives every host session: the plugin captures it at construction and
//! never re-reads it, so re-opening this same instance in place is what re-arms subtitle
//! emission when a new session reattaches. Connecting lives in [`crate::pipe_connect`].

use std::sync::Mutex;

use gr_hook_ipc::HookMessage;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::Storage::FileSystem::WriteFile;

/// Connection to the host pipe. The stored handle is kept as `usize` so the client is
/// `Send + Sync` (raw `HANDLE` is a pointer); `0` means "not connected". `rx_buf` holds
/// bytes read past a newline so `recv_line` can be called repeatedly.
///
/// **Threading invariant:** `connect` / `reconnect_blocking` / `recv_line` / `disconnect` are
/// called only from the runtime's bootstrap thread; `send` is called from the game's own
/// threads (plugin detour callbacks). Nothing else may close the handle, or `disconnect`
/// would race an in-flight `ReadFile` onto a reused handle value.
pub struct PipeClient {
    pub(crate) handle: Mutex<usize>,
    pub(crate) rx_buf: Mutex<Vec<u8>>,
}

impl Default for PipeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeClient {
    pub fn new() -> Self {
        Self {
            handle: Mutex::new(0),
            rx_buf: Mutex::new(Vec::new()),
        }
    }

    /// `true` while a host session is connected. Between sessions this is `false` and stays
    /// that way until the bootstrap thread re-opens the pipe, so callers on the game's
    /// threads can cheaply skip work that would only be thrown away.
    pub fn is_connected(&self) -> bool {
        *self.handle.lock().expect("pipe mutex poisoned") != 0
    }

    /// Encode and send a message as one newline-terminated JSON line. Returns `true` on a
    /// complete write. A failed write is recorded to the diagnostic log (the pipe can't
    /// report its own failure) and returns `false`; never panics across the FFI boundary.
    ///
    /// Being disconnected is the expected steady state between sessions, so it is a silent
    /// `false` — and it is checked *before* encoding, since serialising a message we cannot
    /// send is pure waste on the game's thread.
    pub fn send(&self, message: &HookMessage) -> bool {
        if !self.is_connected() {
            return false;
        }
        let line = match message.encode_line() {
            Ok(line) => line,
            Err(e) => {
                crate::diag::diag(&format!("send: encode failed: {e}"));
                return false;
            }
        };
        let guard = self.handle.lock().expect("pipe mutex poisoned");
        if *guard == 0 {
            return false;
        }
        let handle = *guard as HANDLE;
        let bytes = line.as_bytes();
        let mut written: u32 = 0;
        let ok = unsafe {
            WriteFile(
                handle,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                &mut written,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            crate::diag::diag(&format!(
                "send: WriteFile failed err={err} bytes={}",
                bytes.len()
            ));
            return false;
        }
        if written as usize != bytes.len() {
            crate::diag::diag(&format!(
                "send: short write {written}/{} bytes",
                bytes.len()
            ));
            return false;
        }
        true
    }

    /// Close the pipe handle if open and drop any buffered input.
    ///
    /// Clearing `rx_buf` matters across sessions: a partial line left over from a host that
    /// vanished mid-write would otherwise be prepended to the next session's `Init` line and
    /// fail to decode.
    pub fn disconnect(&self) {
        let mut guard = self.handle.lock().expect("pipe mutex poisoned");
        if *guard != 0 {
            unsafe { CloseHandle(*guard as HANDLE) };
            *guard = 0;
        }
        self.rx_buf.lock().expect("rx buffer poisoned").clear();
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}
