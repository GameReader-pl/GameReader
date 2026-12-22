//! Opening (and re-opening) the host pipe — the `PipeClient` methods the bootstrap thread
//! drives, split out from the read/write path in [`crate::pipe_client`].
//!
//! The runtime outlives any single host session: when a session stops, the host closes its
//! server and we go back to polling for the next one. That poll is what makes a second HOOK
//! session work without re-injecting.

use std::io;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::CreateFileW;

use crate::pipe_client::PipeClient;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

/// Attempts made by the bounded [`PipeClient::connect`], at [`RETRY_DELAY`] apart.
const CONNECT_ATTEMPTS: usize = 40;

/// Delay between bounded connect attempts.
const RETRY_DELAY: Duration = Duration::from_millis(100);

/// How often [`PipeClient::reconnect_blocking`] looks for the next host session. Two syscalls
/// a second while idle, and a reattach lands well inside the host's connect budget.
const RECONNECT_POLL: Duration = Duration::from_millis(500);

impl PipeClient {
    /// Connect to `pipe_name`, retrying briefly while the host finishes setting up its
    /// server. Opened read+write: the host writes the `Init` line to us, and we write
    /// subtitles/logs back. Gives up after ~4 s with the last attempt's Windows error, which
    /// tells a missing host (2) from one that refuses us (5).
    pub fn connect(&self, pipe_name: &str) -> io::Result<()> {
        let wide = wide(pipe_name);
        let mut result = self.try_open(&wide);
        for _ in 1..CONNECT_ATTEMPTS {
            if result.is_ok() {
                break;
            }
            thread::sleep(RETRY_DELAY);
            result = self.try_open(&wide);
        }
        result
    }

    /// Wait indefinitely for a host session to appear on `pipe_name`, then connect.
    ///
    /// Unlike [`PipeClient::connect`] this never gives up: between sessions there is simply
    /// no server to connect to, and the game may sit like that for hours. That idle state is
    /// silent, and so is a busy pipe: right after a session ends the host may not have closed
    /// its end yet, and reporting that would overwrite why the session failed. Any other error
    /// goes to `report`, and is not repeated on every poll.
    pub fn reconnect_blocking(&self, pipe_name: &str, mut report: impl FnMut(&io::Error)) {
        let wide = wide(pipe_name);
        let mut reported = None;
        loop {
            let Err(error) = self.try_open(&wide) else {
                return;
            };
            let code = error.raw_os_error();
            let waiting = [ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY]
                .iter()
                .any(|&expected| code == Some(expected as i32));
            if !waiting && code != reported {
                report(&error);
                reported = code;
            }
            thread::sleep(RECONNECT_POLL);
        }
    }

    /// One `CreateFileW` attempt. The syscall runs **outside** the handle mutex — `send`
    /// holds that mutex across `WriteFile` from the game's threads, so blocking work under it
    /// would stall the game.
    fn try_open(&self, wide_name: &[u16]) -> io::Result<()> {
        // SAFETY: `wide_name` is a NUL-terminated UTF-16 buffer that outlives the call; the
        // returned handle is validated before it is stored, and closed by `disconnect`.
        let handle = unsafe {
            CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                core::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                core::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        *self.handle.lock().expect("pipe mutex poisoned") = handle as usize;
        Ok(())
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(core::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, PIPE_ACCESS_OUTBOUND};
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};

    use super::wide;
    use crate::pipe_client::PipeClient;

    fn unique_pipe(tag: &str) -> String {
        format!(
            r"\\.\pipe\gr_hook_connect_test_{}_{tag}",
            std::process::id()
        )
    }

    fn create_server(name: &str, access: u32) -> OwnedHandle {
        // SAFETY: the name is NUL-terminated and outlives the call; the handle is checked
        // before it is owned.
        unsafe {
            let handle = CreateNamedPipeW(
                wide(name).as_ptr(),
                access,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                1,
                4096,
                4096,
                0,
                core::ptr::null(),
            );
            assert!(handle != INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
            OwnedHandle::from_raw_handle(handle)
        }
    }

    #[test]
    fn a_missing_host_and_a_refusing_host_are_told_apart() {
        let name = unique_pipe("codes");
        let pipe = PipeClient::new();
        let missing = pipe.try_open(&wide(&name)).expect_err("no server yet");
        assert_eq!(missing.raw_os_error(), Some(ERROR_FILE_NOT_FOUND as i32));

        // A send-only server refuses our read+write open, like one whose permissions do.
        let _server = create_server(&name, PIPE_ACCESS_OUTBOUND);
        let refused = pipe.try_open(&wide(&name)).expect_err("write is refused");
        assert_eq!(refused.raw_os_error(), Some(ERROR_ACCESS_DENIED as i32));
    }

    /// The session loop re-polls the moment a session fails, before the host has closed its
    /// end. That must not replace the failure already in the log.
    #[test]
    fn a_pipe_still_held_by_the_previous_session_is_not_reported() {
        let name = unique_pipe("busy");
        let previous = create_server(&name, PIPE_ACCESS_DUPLEX);
        let occupant = PipeClient::new();
        occupant.connect(&name).expect("takes the only instance");

        let (reports, received) = mpsc::channel();
        let (connected, done) = mpsc::channel();
        let client_name = name.clone();
        thread::spawn(move || {
            let pipe = PipeClient::new();
            pipe.reconnect_blocking(&client_name, |error| {
                let _ = reports.send(error.raw_os_error());
            });
            let _ = connected.send(());
        });

        let reported = received.recv_timeout(Duration::from_millis(1200));
        assert_eq!(reported, Err(mpsc::RecvTimeoutError::Timeout));

        drop(occupant);
        drop(previous);
        let _next = create_server(&name, PIPE_ACCESS_DUPLEX);
        done.recv_timeout(Duration::from_secs(5))
            .expect("connects to the next session");
    }

    #[test]
    fn a_refusal_is_reported_once_and_polling_continues() {
        let name = unique_pipe("report");
        let refusing = create_server(&name, PIPE_ACCESS_OUTBOUND);

        let (reports, received) = mpsc::channel();
        let (connected, done) = mpsc::channel();
        let client_name = name.clone();
        thread::spawn(move || {
            let pipe = PipeClient::new();
            pipe.reconnect_blocking(&client_name, |error| {
                let _ = reports.send(error.raw_os_error());
            });
            let _ = connected.send(());
        });

        let first = received.recv_timeout(Duration::from_secs(5));
        assert_eq!(first, Ok(Some(ERROR_ACCESS_DENIED as i32)));
        // Later polls hit the same refusal and stay quiet.
        let repeated = received.recv_timeout(Duration::from_millis(1200));
        assert_eq!(repeated, Err(mpsc::RecvTimeoutError::Timeout));

        drop(refusing);
        let _accepting = create_server(&name, PIPE_ACCESS_DUPLEX);
        done.recv_timeout(Duration::from_secs(5))
            .expect("connects once a host accepts");
    }
}
