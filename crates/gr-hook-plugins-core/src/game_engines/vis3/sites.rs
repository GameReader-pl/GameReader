//! Code-site resolution: validated RVA first, then exactly one signature match.
//!
//! A wrong guess never installs a hook: the RVA is used only when the signature matches
//! there, and the image-wide fallback must be unique. Otherwise the bytes found at the
//! RVA are reported and nothing is installed.

use gr_hook_abi::HookError;

use super::memory::read_u32;
use crate::PluginHost;

/// Absolute address of `signature` in the module at `module_base`.
pub(super) fn resolve(
    host: &PluginHost,
    module_base: usize,
    rva: u32,
    signature: &str,
    label: &str,
) -> Result<usize, HookError> {
    let expected = module_base + rva as usize;
    if matches_at(host, expected, signature) {
        return Ok(expected);
    }
    match host.scan_aob_all(module_base, signature).as_slice() {
        [single] => Ok(*single),
        hits => {
            let seen = host
                .read_bytes(expected, 12)
                .map(|bytes| hex(&bytes))
                .unwrap_or_else(|_| "<unreadable>".to_owned());
            Err(HookError::not_found(format!(
                "Visionaire {label}: RVA {rva:#x} holds {seen}; signature matched {} time(s), \
                 need exactly 1",
                hits.len()
            )))
        }
    }
}

/// Return address of the `E8 rel32` call at `call`, after checking it targets `target`.
pub(super) fn call_return(
    host: &PluginHost,
    call: usize,
    target: usize,
) -> Result<usize, HookError> {
    let opcode = host
        .read_bytes(call, 1)
        .ok()
        .and_then(|bytes| bytes.first().copied());
    let rel = read_u32(host, call + 1).map(|rel| rel as i32);
    let ret = call + 5;
    match (opcode, rel) {
        (Some(0xE8), Some(rel)) if ret.wrapping_add_signed(rel as isize) == target => Ok(ret),
        _ => Err(HookError::not_found(format!(
            "Visionaire call at {call:#x} does not target {target:#x}"
        ))),
    }
}

fn matches_at(host: &PluginHost, addr: usize, signature: &str) -> bool {
    let pattern: Option<Vec<Option<u8>>> = signature
        .split_whitespace()
        .map(|token| match token {
            "?" | "??" => Some(None),
            hex => u8::from_str_radix(hex, 16).ok().map(Some),
        })
        .collect();
    let Some(pattern) = pattern else {
        return false;
    };
    host.read_bytes(addr, pattern.len()).is_ok_and(|bytes| {
        bytes
            .iter()
            .zip(&pattern)
            .all(|(byte, expected)| expected.is_none_or(|expected| expected == *byte))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}
