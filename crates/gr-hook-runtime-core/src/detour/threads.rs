//! Enumerating the game's threads so a patch can be applied while they are all stopped.

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

/// Thread IDs of every thread in this process **except the caller's**.
///
/// Excluding ourselves is not an optimisation: `SuspendThread` on the calling thread would
/// stop the very thread that is meant to write the patch and resume everyone else, deadlocking
/// the game permanently.
pub(crate) fn other_process_threads() -> Vec<u32> {
    let mut ids = Vec::new();
    let process_id = unsafe { GetCurrentProcessId() };
    let current_tid = unsafe { GetCurrentThreadId() };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return ids;
    }

    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;

    unsafe {
        if Thread32First(snapshot, &mut entry) != 0 {
            loop {
                if entry.th32OwnerProcessID == process_id && entry.th32ThreadID != current_tid {
                    ids.push(entry.th32ThreadID);
                }
                if Thread32Next(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_lists_the_calling_thread() {
        let current = unsafe { GetCurrentThreadId() };
        assert!(!other_process_threads().contains(&current));
    }

    #[test]
    fn sees_a_thread_we_just_spawned() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            tx.send(unsafe { GetCurrentThreadId() }).expect("send tid");
            // Stay alive until the assertion below has run.
            let _ = done_rx.recv();
        });

        let spawned = rx.recv().expect("receive tid");
        assert!(other_process_threads().contains(&spawned));

        let _ = done_tx.send(());
        handle.join().expect("join");
    }
}
