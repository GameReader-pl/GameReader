//! `FString` reads through the host's fault-safe memory service.
//!
//! An `FString` is a `TArray<TCHAR>`: `{ Data: *TCHAR, Num: i32, Max: i32 }`, where `Num`
//! counts UTF-16 code units **including** the NUL terminator. Reads go through
//! [`PluginHost::read_bytes`], so a stale or garbage pointer yields `None` instead of a fault.

use crate::PluginHost;

/// Byte offset of `FString::Data`.
pub const FSTRING_DATA: usize = 0x00;
/// Byte offset of `FString::Num`.
pub const FSTRING_NUM: usize = 0x08;
/// Size of the `FString` header (`Data`, `Num`, `Max`).
pub const FSTRING_SIZE: usize = 0x10;
/// Longest string accepted, in UTF-16 code units including the terminator.
pub const MAX_FSTRING_CHARS: usize = 4096;

/// Decode the `FString` header at `addr`.
pub fn read_fstring(host: &PluginHost, addr: usize) -> Option<String> {
    let header = host.read_bytes(addr, FSTRING_SIZE).ok()?;
    let (data, num) = parse_header(&header, 0)?;
    read_tchars(host, data, num)
}

/// `(Data, Num)` of an `FString` header at `offset` inside an already-read block.
pub(super) fn parse_header(block: &[u8], offset: usize) -> Option<(usize, i32)> {
    let data = block.get(offset + FSTRING_DATA..offset + FSTRING_DATA + 8)?;
    let num = block.get(offset + FSTRING_NUM..offset + FSTRING_NUM + 4)?;
    Some((
        u64::from_le_bytes(data.try_into().ok()?) as usize,
        i32::from_le_bytes(num.try_into().ok()?),
    ))
}

/// Decode `num` UTF-16 code units at `data`; the last one must be the NUL terminator, which
/// rejects most non-string `{pointer, int}` pairs.
pub(super) fn read_tchars(host: &PluginHost, data: usize, num: i32) -> Option<String> {
    let num = usize::try_from(num).ok()?;
    if data == 0 || !(2..=MAX_FSTRING_CHARS).contains(&num) {
        return None;
    }
    let bytes = host.read_bytes(data, num * 2).ok()?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    let (&terminator, text) = units.split_last()?;
    (terminator == 0).then(|| String::from_utf16_lossy(text))
}
