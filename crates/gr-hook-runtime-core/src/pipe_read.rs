//! Receiving from the host **without ever parking in a read**.
//!
//! The pipe handle is synchronous (no `FILE_FLAG_OVERLAPPED`), and Windows serialises I/O on
//! a synchronous file object: a pending `ReadFile` blocks any `WriteFile` another thread
//! issues on the same handle, for as long as the read is outstanding. The runtime writes from
//! the *game's* threads (plugin detour callbacks calling `emit_subtitle`), so a bootstrap
//! thread parked in `ReadFile` would freeze the game on its first subtitle — measured at
//! exactly the read's full duration, and diagnosed in the wild as an `AppHangB1` on RDR2.
//!
//! So every read here is preceded by `PeekNamedPipe` and bounded by the bytes it reports as
//! already buffered, which makes the `ReadFile` return immediately. Waiting is done by
//! sleeping between peeks, never by holding an outstanding I/O request.

use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

use crate::pipe_client::PipeClient;

/// Gap between peeks while waiting for a line the host is expected to send imminently.
const RECV_POLL: Duration = Duration::from_millis(10);

/// Gap between peeks while idling in a live session, waiting only for the host to go away.
/// Nothing is expected to arrive, so this is purely a liveness check.
const LIVENESS_POLL: Duration = Duration::from_millis(500);

/// Outcome of a single non-blocking receive attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    /// A complete line, without its trailing newline.
    Line(String),
    /// Nothing buffered right now; the connection is still up.
    Empty,
    /// The host closed the pipe (or we were never connected).
    Closed,
}

impl PipeClient {
    /// Take one line if the host has already sent it. Never blocks.
    pub fn try_recv_line(&self) -> Received {
        let handle = {
            let guard = self.handle.lock().expect("pipe mutex poisoned");
            if *guard == 0 {
                return Received::Closed;
            }
            *guard as HANDLE
        };

        let mut buf = self.rx_buf.lock().expect("rx buffer poisoned");
        if let Some(line) = take_line(&mut buf) {
            return Received::Line(line);
        }

        // SAFETY: `handle` is a live pipe handle; both calls take checked out-params, and the
        // read is bounded by the byte count the peek just reported as buffered.
        let available = match peek(handle) {
            Some(available) => available,
            None => return Received::Closed,
        };
        if available == 0 {
            return Received::Empty;
        }

        let mut chunk = vec![0u8; available as usize];
        let mut read: u32 = 0;
        let ok = unsafe {
            ReadFile(
                handle,
                chunk.as_mut_ptr().cast(),
                available,
                &mut read,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 || read == 0 {
            return Received::Closed;
        }
        buf.extend_from_slice(&chunk[..read as usize]);

        match take_line(&mut buf) {
            Some(line) => Received::Line(line),
            None => Received::Empty,
        }
    }

    /// Wait up to `timeout` for one line. `None` means the host closed or went silent.
    pub fn recv_line_within(&self, timeout: Duration) -> Option<String> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.try_recv_line() {
                Received::Line(line) => return Some(line),
                Received::Closed => return None,
                Received::Empty => {}
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(RECV_POLL);
        }
    }

    /// Block the bootstrap thread until the host disconnects, without holding any I/O open.
    ///
    /// The host sends nothing after `Init`, so anything that does arrive is drained and
    /// dropped; the only event worth waiting for is the pipe breaking.
    pub fn wait_for_disconnect(&self) {
        loop {
            match self.try_recv_line() {
                Received::Closed => return,
                // Keep draining while lines are queued, then go back to sleeping.
                Received::Line(_) => continue,
                Received::Empty => thread::sleep(LIVENESS_POLL),
            }
        }
    }
}

/// Bytes the pipe already holds for us, or `None` once the peer is gone.
fn peek(handle: HANDLE) -> Option<u32> {
    let mut available: u32 = 0;
    let ok = unsafe {
        PeekNamedPipe(
            handle,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            &mut available,
            core::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

/// Split the first complete line out of `buf`, leaving the remainder for the next call.
fn take_line(buf: &mut Vec<u8>) -> Option<String> {
    let pos = buf.iter().position(|&b| b == b'\n')?;
    let line: Vec<u8> = buf.drain(..=pos).collect();
    // Strip the trailing `\n` (and any `\r`).
    let end = line
        .len()
        .saturating_sub(if line.ends_with(b"\r\n") { 2 } else { 1 });
    Some(String::from_utf8_lossy(&line[..end]).into_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};

    use gr_hook_ipc::{HookMessage, LogLevel};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    use super::take_line;
    use crate::pipe_client::PipeClient;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    /// A host that accepts the connection and then stays silent, like the real one after it
    /// has sent `Init`. Returns the server handle (as `usize`) once a client is attached.
    fn spawn_silent_host(name: String) -> thread::JoinHandle<usize> {
        thread::spawn(move || unsafe {
            let handle = CreateNamedPipeW(
                wide(&name).as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                1,
                65536,
                65536,
                0,
                core::ptr::null(),
            );
            assert!(handle != INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
            ConnectNamedPipe(handle, core::ptr::null_mut());
            handle as usize
        })
    }

    /// The regression that hung RDR2: the pipe handle is synchronous, so an outstanding
    /// `ReadFile` serialises every `WriteFile` another thread issues on it. The plugin's
    /// detours call `send` from the *game's* threads while the bootstrap thread waits for the
    /// host to disconnect — if that wait holds a read open, the game freezes on its first
    /// subtitle. `wait_for_disconnect` must therefore never leave a read outstanding.
    #[test]
    fn a_game_thread_send_is_not_blocked_by_the_disconnect_watcher() {
        let name = format!(
            r"\\.\pipe\gr_hook_read_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let host = spawn_silent_host(name.clone());
        thread::sleep(Duration::from_millis(100));

        let pipe = Arc::new(PipeClient::new());
        pipe.connect(&name).expect("client should connect");
        let server = host.join().expect("host accepts the connection");

        let watcher = {
            let pipe = Arc::clone(&pipe);
            thread::spawn(move || pipe.wait_for_disconnect())
        };
        // Let the watcher settle into its wait before writing.
        thread::sleep(Duration::from_millis(200));

        // The sends run on their own thread: a regression blocks them *forever*, and a test
        // that hangs is useless. Timing out on the channel turns that into a clean failure.
        let (tx, rx) = mpsc::channel();
        let sender = {
            let pipe = Arc::clone(&pipe);
            thread::spawn(move || {
                let message = HookMessage::Log {
                    level: LogLevel::Info,
                    message: "subtitle from a game thread".to_owned(),
                };
                let started = Instant::now();
                let all_sent = (0..5).all(|_| pipe.send(&message));
                let _ = tx.send((all_sent, started.elapsed()));
            })
        };
        let outcome = rx.recv_timeout(Duration::from_secs(2));

        // Tear down before asserting so no thread is left parked on a failure.
        unsafe { CloseHandle(server as _) };
        watcher.join().expect("watcher notices the disconnect");
        sender.join().expect("sender thread");

        let (all_sent, elapsed) = outcome.expect(
            "sends from a game thread never completed — the disconnect watcher is holding a \
             read open on the pipe, which is what hung the game",
        );
        assert!(all_sent, "sends should succeed while the host is connected");
        assert!(
            elapsed < Duration::from_millis(250),
            "sends took {elapsed:?}"
        );
    }

    #[test]
    fn takes_one_line_and_keeps_the_remainder() {
        let mut buf = b"first\nsecond".to_vec();
        assert_eq!(take_line(&mut buf).as_deref(), Some("first"));
        assert_eq!(buf, b"second");
    }

    #[test]
    fn strips_carriage_returns() {
        let mut buf = b"line\r\n".to_vec();
        assert_eq!(take_line(&mut buf).as_deref(), Some("line"));
        assert!(buf.is_empty());
    }

    #[test]
    fn an_incomplete_line_is_left_alone() {
        let mut buf = b"partial".to_vec();
        assert_eq!(take_line(&mut buf), None);
        assert_eq!(buf, b"partial");
    }
}
