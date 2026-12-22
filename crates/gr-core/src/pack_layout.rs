//! Canonical filenames inside a voice-pack zip archive. Centralised so pack
//! importers, the pack author wizard, the pack validator, and the runtime
//! loader all read and write the same magic strings.

/// Path of the per-pack manifest inside the zip root.
pub const MANIFEST_ENTRY: &str = "manifest.json";
/// Path of the per-pack runtime overrides (`VoicePackSettings`) inside the zip root.
pub const SETTINGS_ENTRY: &str = "settings.json";
/// Path of the per-pack subtitles file inside the zip root.
pub const SUBTITLES_ENTRY: &str = "subtitles.json";
/// Path of the OCR ROI preset (`Preset`) embedded inside the zip root. Presence enables the OCR source.
pub const PRESET_ENTRY: &str = "preset.json";
/// Filename of the HOOK plugin DLL at the zip root. Presence enables the HOOK source.
pub const PLUGIN_ENTRY: &str = "plugin.dll";
/// Directory under the zip root that holds the per-line Opus audio files (`audio/{id}.opus`).
pub const AUDIO_DIR: &str = "audio";
/// Directory under the zip root that holds the cover art (`images/cover.{jpg,jpeg,png,webp}` plus extras).
pub const IMAGES_DIR: &str = "images";

/// Cover filenames accepted inside a pack's `images/` folder, in priority
/// order — the first one present in the zip becomes the pack's cover path.
pub const COVER_CANDIDATES: [&str; 4] = [
    "images/cover.jpg",
    "images/cover.jpeg",
    "images/cover.png",
    "images/cover.webp",
];
