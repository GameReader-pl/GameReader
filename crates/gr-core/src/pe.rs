//! Portable Executable (PE) format parser.
//!
//! A pure byte-slice → domain enum function with no I/O. Used by both the
//! runtime importer (sniff the arch of a `plugin.dll` extracted from an
//! installed pack) and the dev-tool validator (gate the wizard's
//! `plugin.dll` against non-PE junk). The hook staging sniffer lives in
//! `gr-hook` separately.

use crate::PluginArch;

/// Parse the COFF `Machine` field of a PE image: `MZ` → `e_lfanew` →
/// `PE\0\0` → Machine u16.
///
/// Returns `None` when the slice is too short, lacks the MZ / PE markers,
/// or carries an unrecognised Machine (e.g. ARM64).
pub fn arch_from_pe(bytes: &[u8]) -> Option<PluginArch> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    if bytes.len() < pe_off + 6 || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes(bytes[pe_off + 4..pe_off + 6].try_into().ok()?);
    match machine {
        0x8664 => Some(PluginArch::X64),
        0x014c => Some(PluginArch::X86),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x46];
        bytes[0] = b'M';
        bytes[1] = b'Z';
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    #[test]
    fn recognises_x64() {
        assert_eq!(arch_from_pe(&fake_pe(0x8664)), Some(PluginArch::X64));
    }

    #[test]
    fn recognises_x86() {
        assert_eq!(arch_from_pe(&fake_pe(0x014c)), Some(PluginArch::X86));
    }

    #[test]
    fn rejects_unknown_machine() {
        // ARM64 (0xAA64) is intentionally unsupported by the plugin arch enum.
        assert_eq!(arch_from_pe(&fake_pe(0xAA64)), None);
    }

    #[test]
    fn rejects_non_mz() {
        let mut bytes = fake_pe(0x8664);
        bytes[0] = b'X';
        assert_eq!(arch_from_pe(&bytes), None);
    }

    #[test]
    fn rejects_too_short() {
        assert_eq!(arch_from_pe(&[0u8; 0x10]), None);
    }
}
