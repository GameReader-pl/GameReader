//! Pointer-sized reads through the host's fault-safe memory service, for the UE4 readers
//! that run on game threads inside detours (the raw `mem` readers are for discovery scans
//! over pages already validated with `VirtualQuery`).

use crate::PluginHost;

/// The non-null 64-bit pointer stored at `addr`.
pub(super) fn read_ptr(host: &PluginHost, addr: usize) -> Option<usize> {
    let bytes: [u8; 8] = host.read_bytes(addr, 8).ok()?.try_into().ok()?;
    let value = u64::from_le_bytes(bytes) as usize;
    (value != 0).then_some(value)
}
