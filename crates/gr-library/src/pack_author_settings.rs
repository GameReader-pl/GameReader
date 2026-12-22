use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use gr_core::{Preset, VoicePack, VoicePackError, VoicePackSettings, PRESET_ENTRY, SETTINGS_ENTRY};
use serde::de::DeserializeOwned;

/// Reloads the author's preset and settings from the installed ZIP.
///
/// Missing optional entries clear stale metadata. Read or validation failures leave
/// the pack unchanged, so callers can fail before deleting user overrides.
pub fn reload_pack_author_settings(
    root: &Path,
    pack: &mut VoicePack,
) -> Result<(), VoicePackError> {
    let path = root.join(&pack.file_path);
    let file = File::open(&path).map_err(|error| VoicePackError::IoError {
        path: path.clone(),
        source: error,
    })?;
    // The central directory contains one small record per clip, even on a settings-only read.
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|error| VoicePackError::InvalidZip(error.to_string()))?;
    let preset: Option<Preset> =
        read_optional(&mut archive, PRESET_ENTRY).map_err(VoicePackError::InvalidPreset)?;
    let settings: Option<VoicePackSettings> =
        read_optional(&mut archive, SETTINGS_ENTRY).map_err(VoicePackError::InvalidSettings)?;
    if let Some(settings) = &settings {
        settings
            .validate()
            .map_err(|error| VoicePackError::InvalidSettings(error.to_string()))?;
    }
    pack.preset = preset;
    pack.settings = settings;
    Ok(())
}

fn read_optional<T: DeserializeOwned>(
    archive: &mut zip::ZipArchive<BufReader<File>>,
    name: &str,
) -> Result<Option<T>, String> {
    match archive.by_name(name) {
        Ok(entry) => serde_json::from_reader(entry)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}
