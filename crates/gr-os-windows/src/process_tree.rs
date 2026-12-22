//! Process-tree walk used to resolve a `DuckingScope` into a concrete set of pids.
//!
//! Two callers, both in `windows_impl`: excluding our own app (Tauri hosts its WebView2
//! renderers in separate processes, so our pid alone is not "our audio"), and including a
//! game's helper processes when only its main window was picked.

#![allow(unsafe_code)]

use std::collections::HashSet;
use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// `root` plus every transitive child, from a single toolhelp snapshot.
///
/// Always contains `root`: if the snapshot fails the result degrades to the exact pid
/// rather than to an empty (or, worse, over-broad) set. The walk is depth-first with the
/// result doubling as the visited set, so a cyclic parent chain terminates.
///
/// `th32ParentProcessID` is not a reliable edge on its own — Windows recycles pids, so an
/// unrelated process whose real parent has exited can point at a pid we now hold. Each
/// edge is therefore confirmed against process creation times: a parent cannot have been
/// created after its child. Edges where either time is unreadable are kept, since a
/// protected process is far more likely to be a genuine child than a pid collision.
pub(crate) fn process_tree(root: u32) -> HashSet<u32> {
    let Some(mut entries) = snapshot_processes() else {
        tracing::warn!(
            root,
            "process snapshot failed; ducking scope falls back to a single pid"
        );
        return HashSet::from([root]);
    };
    descendants(root, &mut entries, creation_time)
}

fn descendants(
    root: u32,
    entries: &mut [(u32, u32)],
    mut created: impl FnMut(u32) -> Option<u64>,
) -> HashSet<u32> {
    // Group siblings in the snapshot itself. Toolhelp reports one row per PID,
    // so the timestamp checked for a child can travel with it on the stack.
    entries.sort_unstable_by_key(|&(_, parent)| parent);
    let mut tree = HashSet::from([root]);
    let mut pending = Vec::new();
    let mut current = Some((root, None));
    while let Some((parent, mut parent_time)) = current {
        let start = entries.partition_point(|&(_, pid)| pid < parent);
        for &(child, owner) in &entries[start..] {
            if owner != parent {
                break;
            }
            if child == 0 || tree.contains(&child) {
                continue;
            }
            // Only the root has no incoming edge. Look it up lazily so a
            // childless game never opens a process handle for this walk.
            let parent_at = *parent_time.get_or_insert_with(|| created(parent));
            let child_at = created(child);
            if matches!((parent_at, child_at), (Some(p), Some(c)) if p > c) {
                continue;
            }
            tree.insert(child);
            pending.push((child, Some(child_at)));
        }
        current = pending.pop();
    }
    tree
}

/// Process creation time as a 100 ns FILETIME tick count, or `None` if the process is
/// gone or not queryable.
fn creation_time(pid: u32) -> Option<u64> {
    // SAFETY: OpenProcess / GetProcessTimes go through the windows crate's checked
    // wrappers. The handle is closed on every path (no early return between open and
    // close), and the four FILETIME outs are stack locals that outlive the call.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(handle);
        ok.then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }
}

/// Every live process as `(pid, parent_pid)`, or `None` if the snapshot could not be taken.
fn snapshot_processes() -> Option<Vec<(u32, u32)>> {
    // SAFETY: the standard toolhelp walk. `dwSize` is set before the first call as the
    // API requires, the entry is a stack local written only by the two Process32* calls,
    // and the snapshot handle is closed before returning on every path.
    unsafe {
        let snapshot: HANDLE = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // Typical Windows desktops have 250–400 processes; pre-sized to the
        // upper end so the first-fill-grow-copy storm (4 → 8 → 16 → … → 512)
        // never happens on the per-`duck()` hot path.
        let mut out = Vec::with_capacity(512);
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                out.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        Some(out)
    }
}

#[cfg(test)]
mod tests;
