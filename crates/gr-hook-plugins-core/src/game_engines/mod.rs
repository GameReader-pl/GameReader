//! Reusable game-engine adapters shared by per-game hook plugins.
//!
//! - [`gms2`] resolves retained GameMaker Studio 2 function names.
//! - [`rage`] normalizes RAGE-engine subtitle text.
//! - `ue4` (Windows-only) holds the UE4 ProcessEvent hook engine, reflection lookups,
//!   signature/pinned sites and FString/FText/FFrame readers.
//! - [`unity_mono`] resolves Unity Mono managed methods to hookable native entries.
//! - [`vis3`] captures Visionaire Studio 3 speech and movie subtitles.

pub mod gms2;
pub mod rage;
pub mod unity_mono;
pub mod vis3;

#[cfg(windows)]
pub mod ue4;
