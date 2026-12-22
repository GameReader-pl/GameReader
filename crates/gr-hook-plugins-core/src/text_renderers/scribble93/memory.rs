use crate::PluginHost;

pub(super) fn read_u32(host: &PluginHost, addr: usize) -> Option<u32> {
    let bytes: [u8; 4] = host.read_bytes(addr, 4).ok()?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

pub(super) fn read_usize(host: &PluginHost, addr: usize) -> Option<usize> {
    let bytes: [u8; 8] = host.read_bytes(addr, 8).ok()?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes) as usize)
}

pub(super) fn valid_pointer(value: usize) -> bool {
    value >= 0x10000
}
