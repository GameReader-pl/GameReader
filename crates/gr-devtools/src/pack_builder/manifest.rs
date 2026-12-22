use std::fs;
use std::path::Path;

use gr_core::{VoicePackManifest, MANIFEST_ENTRY};
use serde_json::Value;

use super::types::{io_err, PackBuildError};

pub(super) fn resolve_manifest_bytes(
    dir: &Path,
    has_preset: bool,
    has_plugin: bool,
) -> Result<Vec<u8>, PackBuildError> {
    let path = dir.join(MANIFEST_ENTRY);
    if !path.is_file() {
        return Err(PackBuildError::MissingManifest);
    }
    let text = fs::read_to_string(&path).map_err(|error| io_err(&path, error))?;
    let mut value: Value = serde_json::from_str(&text)
        .map_err(|error| PackBuildError::InvalidManifest(error.to_string()))?;
    VoicePackManifest::parse(value.clone())
        .map_err(|error| PackBuildError::InvalidManifest(error.to_string()))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| PackBuildError::InvalidManifest("root must be an object".to_owned()))?;
    object.insert("has_preset".to_owned(), Value::Bool(has_preset));
    object.insert("has_plugin".to_owned(), Value::Bool(has_plugin));
    VoicePackManifest::parse(value.clone())
        .map_err(|error| PackBuildError::InvalidManifest(error.to_string()))?;
    serde_json::to_vec_pretty(&value)
        .map_err(|error| PackBuildError::InvalidManifest(error.to_string()))
}
