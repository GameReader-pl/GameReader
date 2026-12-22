//! Guarded reads of the 32-bit Visionaire player's memory through the host.

use crate::PluginHost;

/// Chunk size for NUL-terminated string reads; never crosses a page boundary.
const PAGE: usize = 0x1000;

pub(super) fn read_u32(host: &PluginHost, addr: usize) -> Option<u32> {
    let bytes: [u8; 4] = host.read_bytes(addr, 4).ok()?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

pub(super) fn read_i32(host: &PluginHost, addr: usize) -> Option<i32> {
    read_u32(host, addr).map(|value| value as i32)
}

/// A 32-bit pointer; Visionaire 3 ships x86 players only.
pub(super) fn read_ptr(host: &PluginHost, addr: usize) -> Option<usize> {
    read_u32(host, addr).map(|value| value as usize)
}

pub(super) fn read_f64(host: &PluginHost, addr: usize) -> Option<f64> {
    let bytes: [u8; 8] = host.read_bytes(addr, 8).ok()?.try_into().ok()?;
    Some(f64::from_le_bytes(bytes))
}

/// Bytes up to the NUL at or after `addr`, or `None` when unreadable or longer than `max`.
pub(super) fn read_c_bytes(host: &PluginHost, addr: usize, max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut cursor = addr;
    while out.len() < max {
        let chunk = (PAGE - cursor % PAGE).min(max - out.len());
        let bytes = host.read_bytes(cursor, chunk).ok()?;
        if let Some(end) = bytes.iter().position(|&byte| byte == 0) {
            out.extend_from_slice(&bytes[..end]);
            return Some(out);
        }
        out.extend_from_slice(&bytes);
        cursor += chunk;
    }
    None
}
