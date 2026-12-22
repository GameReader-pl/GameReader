use super::memory::{read_u32, read_usize, valid_pointer};
use crate::PluginHost;

pub(super) const MAX_TEXT_LEN: usize = 8192;

fn read_c_string(host: &PluginHost, addr: usize) -> Option<String> {
    let mut bytes = Vec::new();
    while bytes.len() < MAX_TEXT_LEN {
        let current = addr.checked_add(bytes.len())?;
        let page_remaining = 4096 - current % 4096;
        let size = page_remaining.min(128).min(MAX_TEXT_LEN - bytes.len());
        let chunk = host.read_bytes(current, size).ok()?;
        for byte in chunk {
            if byte == 0 {
                return (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned());
            }
            if byte < 0x20 && byte != b'\t' && byte != b'\n' {
                return None;
            }
            bytes.push(byte);
        }
    }
    None
}

/// Follows up to five pointer hops to either a GameMaker ref-string or a C string.
pub(super) fn resolve_string(host: &PluginHost, mut value: usize) -> Option<String> {
    for _ in 0..5 {
        if !valid_pointer(value) {
            return None;
        }
        if read_u32(host, value.checked_add(0x18)?) == Some(0x00ff_ffff) {
            let length = read_u32(host, value.checked_add(0x14)?)? as usize;
            if (1..=MAX_TEXT_LEN).contains(&length) {
                let bytes = host.read_bytes(value.checked_add(0x20)?, length).ok()?;
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        if let Some(text) = read_c_string(host, value) {
            return Some(text);
        }
        value = read_usize(host, value)?;
    }
    None
}
