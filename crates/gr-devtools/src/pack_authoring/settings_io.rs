use std::fs;
use std::path::Path;

use gr_core::{VoicePackSettings, SETTINGS_ENTRY};

use super::types::{io_err, PackAuthoringError};

pub fn read_pack_settings(dir: &Path) -> Result<Option<VoicePackSettings>, PackAuthoringError> {
    let path = dir.join(SETTINGS_ENTRY);
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path).map_err(|error| io_err(&path, error))?;
    let settings: VoicePackSettings = serde_json::from_str(&text)
        .map_err(|error| PackAuthoringError::InvalidSettings(error.to_string()))?;
    settings
        .validate()
        .map_err(|error| PackAuthoringError::InvalidSettings(error.to_string()))?;
    Ok(Some(settings))
}

pub fn write_pack_settings(
    dir: &Path,
    settings: &VoicePackSettings,
) -> Result<(), PackAuthoringError> {
    settings
        .validate()
        .map_err(|error| PackAuthoringError::InvalidSettings(error.to_string()))?;
    let path = dir.join(SETTINGS_ENTRY);
    if settings.is_empty() {
        match fs::remove_file(&path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_err(&path, error)),
        }
    }
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|error| PackAuthoringError::InvalidSettings(error.to_string()))?;
    fs::write(&path, bytes).map_err(|error| io_err(&path, error))
}
