use std::fs;
use std::path::Path;

use gr_core::{VoicePackManifest, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::pack_validate::ManifestSummary;

use super::types::{io_err, PackAuthoringError, PackManifestInput};

pub fn write_pack_manifest(
    dir: &Path,
    input: PackManifestInput,
) -> Result<ManifestSummary, PackAuthoringError> {
    let path = dir.join(MANIFEST_ENTRY);
    let id = existing_id(&path).unwrap_or_else(Uuid::new_v4);
    let value = input_value(
        id,
        input,
        dir.join(PRESET_ENTRY).is_file(),
        dir.join(PLUGIN_ENTRY).is_file(),
    )?;
    let manifest = VoicePackManifest::parse(value)
        .map_err(|error| PackAuthoringError::InvalidManifest(error.to_string()))?;
    let bytes = serde_json::to_vec_pretty(&manifest_value(&manifest)?)
        .map_err(|error| PackAuthoringError::InvalidManifest(error.to_string()))?;
    fs::write(&path, bytes).map_err(|error| io_err(&path, error))?;
    Ok(ManifestSummary::from_manifest(&manifest))
}

fn existing_id(path: &Path) -> Option<Uuid> {
    let text = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    Uuid::parse_str(value.get("id")?.as_str()?).ok()
}

fn input_value(
    id: Uuid,
    input: PackManifestInput,
    has_preset: bool,
    has_plugin: bool,
) -> Result<Value, PackAuthoringError> {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(id.to_string()));
    object.insert("name".to_owned(), Value::String(input.name));
    object.insert("version".to_owned(), Value::String(input.version));
    object.insert("author".to_owned(), Value::String(input.author));
    object.insert("tts_engine".to_owned(), Value::String(input.tts_engine));
    if let Some(tts_voice) = input.tts_voice {
        object.insert("tts_voice".to_owned(), Value::String(tts_voice));
    }
    object.insert("has_preset".to_owned(), Value::Bool(has_preset));
    object.insert("has_plugin".to_owned(), Value::Bool(has_plugin));
    if let Some(locale) = input.locale {
        object.insert("locale".to_owned(), Value::String(locale));
    }
    if let Some(description) = input.description {
        object.insert("description".to_owned(), Value::String(description));
    }
    object.insert(
        "requirements".to_owned(),
        serde_json::to_value(input.requirements)
            .map_err(|error| PackAuthoringError::InvalidManifest(error.to_string()))?,
    );
    Ok(Value::Object(object))
}

fn manifest_value(manifest: &VoicePackManifest) -> Result<Value, PackAuthoringError> {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(manifest.id.to_string()));
    object.insert(
        "name".to_owned(),
        Value::String(manifest.name.as_str().to_owned()),
    );
    object.insert(
        "version".to_owned(),
        Value::String(manifest.version.to_string()),
    );
    object.insert("author".to_owned(), Value::String(manifest.author.clone()));
    object.insert(
        "tts_engine".to_owned(),
        Value::String(manifest.tts_engine.as_str().to_owned()),
    );
    if let Some(tts_voice) = &manifest.tts_voice {
        object.insert("tts_voice".to_owned(), Value::String(tts_voice.clone()));
    }
    object.insert("has_preset".to_owned(), Value::Bool(manifest.has_preset));
    object.insert("has_plugin".to_owned(), Value::Bool(manifest.has_plugin));
    if let Some(locale) = &manifest.locale {
        object.insert("locale".to_owned(), Value::String(locale.clone()));
    }
    if let Some(description) = &manifest.description {
        object.insert("description".to_owned(), Value::String(description.clone()));
    }
    if !manifest.requirements.is_empty() {
        object.insert(
            "requirements".to_owned(),
            serde_json::to_value(&manifest.requirements)
                .map_err(|error| PackAuthoringError::InvalidManifest(error.to_string()))?,
        );
    }
    Ok(Value::Object(object))
}
