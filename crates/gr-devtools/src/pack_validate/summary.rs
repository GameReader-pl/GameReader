//! Cheap "is there a manifest, settings, preset, plugin?" probe.
//!
//! Mirrors a tiny subset of `validate_pack_dir` but skips every per-file
//! header sniff. The wizard calls this on folder pick — one small
//! `manifest.json` read + three cheap `Path::is_file()` stats.

use std::fs;
use std::path::Path;

use gr_core::{
    ManifestRequirement, COVER_CANDIDATES, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY,
    SETTINGS_ENTRY,
};
use serde::Deserialize;

use super::types::{ManifestSummary, PackFolderSummary};

#[derive(Deserialize)]
struct RawManifestSummary {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    tts_engine: Option<String>,
    #[serde(default)]
    tts_voice: Option<String>,
    #[serde(default)]
    locale: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    requirements: Option<Vec<ManifestRequirement>>,
}

/// Probe `dir` for the bare minimum the wizard needs to prefill its forms.
pub fn summarize_pack_dir(dir: &Path) -> PackFolderSummary {
    PackFolderSummary {
        manifest: read_manifest_summary(dir),
        has_preset: dir.join(PRESET_ENTRY).is_file(),
        has_plugin: dir.join(PLUGIN_ENTRY).is_file(),
        has_settings: dir.join(SETTINGS_ENTRY).is_file(),
        cover: first_existing_cover(dir),
    }
}

fn first_existing_cover(dir: &Path) -> Option<String> {
    COVER_CANDIDATES
        .iter()
        .find(|candidate| dir.join(candidate).is_file())
        .map(|candidate| candidate.to_string())
}

fn read_manifest_summary(dir: &Path) -> Option<ManifestSummary> {
    let text = fs::read_to_string(dir.join(MANIFEST_ENTRY)).ok()?;
    let raw: RawManifestSummary = serde_json::from_str(&text).ok()?;
    Some(ManifestSummary {
        id: raw.id,
        name: raw.name.unwrap_or_default(),
        version: raw.version.unwrap_or_default(),
        author: raw.author.unwrap_or_default(),
        tts_engine: raw.tts_engine.unwrap_or_default(),
        tts_voice: raw.tts_voice,
        locale: raw.locale,
        description: raw.description,
        requirements: raw.requirements.unwrap_or_default(),
    })
}
