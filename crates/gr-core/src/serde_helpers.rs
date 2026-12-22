//! Shared serde helpers for the u64<->u32 JS-safe-integer clamp used at
//! several tauri-specta boundaries (`CaptureTarget::Window::hwnd`,
//! `VoicePack::zip_size_bytes`, `EntryMeta::file_size_bytes`). Kept in one
//! place so the clamp/saturate policy can't drift between call sites.

use serde::{Deserialize, Deserializer, Serializer};

/// Serializes a `u64` as `u32`, saturating at `u32::MAX` for values that
/// don't fit — the JS safe-integer contract, not a real precision loss for
/// any of the values this is used on (a window HWND, an artifact byte size).
pub(crate) fn serialize_u64_as_u32<S: Serializer>(
    value: &u64,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let clamped = u32::try_from(*value).unwrap_or(u32::MAX);
    serializer.serialize_u32(clamped)
}

/// Deserializes a `u64` field that may still carry a value above `u32::MAX`
/// (a row persisted before the field was clamped down to `u32`), saturating
/// instead of erroring — mirrors [`serialize_u64_as_u32`].
pub(crate) fn deserialize_u32_as_u64<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(u64::deserialize(deserializer)?.min(u64::from(u32::MAX)))
}
