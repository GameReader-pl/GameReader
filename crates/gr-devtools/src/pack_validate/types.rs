//! Public types for the pack validator. `PackValidationReport` and
//! `PackIssue` cross the Tauri boundary (`Serialize + Type`); `ManifestSummary`
//! is the wizard-editable summary of `manifest.json`; `PackFolderSummary`
//! is the cheap "is there a manifest, settings, preset, or plugin?" probe the wizard
//! runs on folder pick without triggering per-file header sniffs.

use gr_core::{ManifestRequirement, VoicePackManifest};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Reports validation progress in **file counts** (not bytes): `(done,
/// total)` where `total` is the number of audio + image files the
/// validator will sniff. Mirrors `pack_builder::ProgressCallback`'s shape
/// but counts files instead of bytes, since header-sniffing cost scales
/// with file count (one `open()` each), not size.
pub type ValidationProgressCallback<'a> = dyn Fn(u32, u32) + Send + Sync + 'a;

/// Cheap folder probe — what the wizard asks for on folder pick. Reads
/// `<dir>/manifest.json` (when present) and stats `preset.json` /
/// `settings.json` / `plugin.dll` (existence only — not parsed). The full
/// per-file validation lives in [`PackValidationReport`] and is reserved for
/// the Validation step.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackFolderSummary {
    /// Parsed `manifest.json` summary when present.
    pub manifest: Option<ManifestSummary>,
    /// `preset.json` exists in the folder (existence only — not parsed).
    pub has_preset: bool,
    /// `plugin.dll` exists in the folder (existence only — not parsed).
    pub has_plugin: bool,
    /// `settings.json` exists in the folder (existence only — not parsed).
    pub has_settings: bool,
    /// Cover image path (relative to the folder root, e.g. `images/cover.jpg`)
    /// — the first existing supported cover filename. `None` when no cover is
    /// present. This is a cheap existence check; header sniffing happens during
    /// full validation.
    pub cover: Option<String>,
}

/// Aggregated validation result. Crosses the Tauri boundary via
/// `tauri-specta` — every field derives `Serialize + Type`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackValidationReport {
    /// Parsed `manifest.json` summary when present. `None` means the folder
    /// has no manifest yet — the wizard will author one.
    pub manifest: Option<ManifestSummary>,
    /// `preset.json` was found and parsed.
    pub has_preset: bool,
    /// `plugin.dll` was found and is a recognised PE DLL.
    pub has_plugin: bool,
    /// `settings.json` was found, parsed, and validated.
    pub has_settings: bool,
    /// Number of entries in `subtitles.json`.
    pub subtitle_count: u32,
    /// Number of files matched by `audio/*.opus` (header + extension check,
    /// with a full libopus decode via `gr-opus` when the wizard requests the
    /// deep pass; the build-time `validate_pack_dir` path is header-only).
    pub clip_count: u32,
    /// Cover image path (relative to the folder root, e.g. `images/cover.jpg`)
    /// — the first of the supported cover extensions that passes header
    /// sniffing. `None` when no cover is present.
    pub cover: Option<String>,
    /// Count of additional art files in `images/` (excluding the cover).
    pub extra_image_count: u32,
    /// Blocking issues — wizard must not advance until these are resolved.
    pub errors: Vec<PackIssue>,
    /// Non-blocking issues — counts include subtitle↔clip mismatches, and a
    /// per-file list of entries that will be **skipped** by the builder
    /// because they are not part of the allowlisted pack layout.
    pub warnings: Vec<PackIssue>,
}

/// Flat, Tauri-serialisable summary of a parsed `manifest.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ManifestSummary {
    pub id: Option<String>,
    pub name: String,
    pub version: String,
    pub author: String,
    pub tts_engine: String,
    pub tts_voice: Option<String>,
    pub locale: Option<String>,
    pub description: Option<String>,
    pub requirements: Vec<ManifestRequirement>,
}

impl ManifestSummary {
    pub(crate) fn from_manifest(manifest: &VoicePackManifest) -> Self {
        Self {
            id: Some(manifest.id.to_string()),
            name: manifest.name.as_str().to_owned(),
            version: manifest.version.to_string(),
            author: manifest.author.clone(),
            tts_engine: manifest.tts_engine.as_str().to_owned(),
            tts_voice: manifest.tts_voice.clone(),
            locale: manifest.locale.clone(),
            description: manifest.description.clone(),
            requirements: manifest.requirements.clone(),
        }
    }
}

/// One validation finding. `path` is `None` for folder-wide issues (missing
/// `subtitles.json`, etc.).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackIssue {
    pub path: Option<String>,
    pub message: String,
}

impl PackIssue {
    pub fn new(path: impl Into<Option<String>>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// How deeply the audio pass inspects each `audio/*.opus` clip. Controls how
/// many times (if at all) a clip file is opened — the dominant cost on large
/// packs, and the Windows Defender scan trigger the validator works to
/// minimise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AudioDepth {
    /// Layout only: classify each entry by extension via `read_dir` —
    /// **never open a clip**. Used by the build-time guard, which runs right
    /// after the wizard's full deep pass and only needs to re-assert the
    /// folder shape, not re-inspect content the deep pass already decoded.
    Structural,
    /// Header sniff (16 magic bytes) per clip — one `open()` each. The public
    /// shallow API and the cheap unit tests.
    Header,
    /// Full in-process `gr-opus` decode per clip — one `open()` each,
    /// read front-to-back. The wizard's Validation-step pass.
    Deep,
}

/// File-extension allowlist for `audio/<id>.opus`. The validator additionally
/// checks the magic bytes — extension alone is never trusted.
pub(super) const AUDIO_EXT: &str = "opus";

/// File extensions accepted under `images/`. The header sniff is matched
/// against the matching `infer` kind.
pub(super) const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Header-slice size read by `infer` for audio / image magic-byte
/// sniffing.
///
/// Sized to cover the deepest signature we care about: `infer`'s Ogg-Opus
/// check reads through offset 35 (the `OpusHead` marker inside the first
/// Ogg page, checked *before* the generic Ogg signature so a `.opus` file
/// is reported as `audio/opus` and not just `audio/ogg`) — comfortably
/// covers WebP's shallower `WEBP` marker at offset 8-11 too.
pub(super) const HEADER_SNIFF_BYTES: usize = 64;
