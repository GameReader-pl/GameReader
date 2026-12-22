//! Preset commands that survive the self-containing-pack refactor. Presets are
//! no longer a separately-installable content type with their own table — they
//! live inside voice packs. What remains serves the **Preset Editor** dev tool
//! and the **packaging tool**:
//!
//! - [`write_local_preset`] exports a `preset.json` to a path (the packaging
//!   tool then bundles it into a pack).

use std::path::PathBuf;

use gr_core::Preset;
use gr_library::load_from_disk;

use crate::error::command_error;

/// Reads a `preset.json` from disk into a [`Preset`]. Used by the Preset Editor
/// and Live-OCR dev tools to load a preset the packaging tool will bundle.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_local_preset(path: PathBuf) -> Result<Preset, String> {
    load_from_disk(&path).map_err(command_error)
}

/// Writes a preset body to `out_path` as pretty JSON, so the Preset Editor can
/// export a `preset.json` the packaging tool consumes. Validated before write.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(preset), err)]
pub async fn write_local_preset(preset: Preset, out_path: PathBuf) -> Result<(), String> {
    preset.validate().map_err(command_error)?;
    let bytes = serde_json::to_vec_pretty(&preset).map_err(command_error)?;
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    std::fs::write(&out_path, bytes).map_err(|e| format!("write {}: {e}", out_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn write_then_read_local_preset_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        // Nested, not-yet-existing parent dir: exercises the create_dir_all branch.
        let out_path = dir.path().join("nested").join("preset.json");
        let preset = Preset::default();

        write_local_preset(preset.clone(), out_path.clone())
            .await
            .expect("write");
        assert!(out_path.is_file());

        let loaded = read_local_preset(out_path).await.expect("read");
        assert_eq!(loaded, preset);
    }

    #[tokio::test]
    async fn write_local_preset_rejects_invalid_preset() {
        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("preset.json");
        let mut preset = Preset::default();
        preset.rois[0].name = String::new(); // empty name fails Preset::validate

        let err = write_local_preset(preset, out_path.clone())
            .await
            .unwrap_err();
        assert!(!err.is_empty());
        assert!(!out_path.exists(), "an invalid preset must not be written");
    }

    #[tokio::test]
    async fn read_local_preset_maps_missing_file_to_an_error_string() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist.json");
        let err = read_local_preset(missing).await.unwrap_err();
        assert!(!err.is_empty());
    }

    #[tokio::test]
    async fn read_local_preset_maps_invalid_json_to_an_error_string() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        std::fs::write(&path, b"not json").unwrap();
        let err = read_local_preset(path).await.unwrap_err();
        assert!(!err.is_empty());
    }
}
