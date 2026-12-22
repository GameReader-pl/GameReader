use std::path::Path;

use gr_core::{Preset, PresetError};
use serde_json::Value;

/// Reads a `preset.json` from disk and parses it as a `Preset`. Used by
/// `GameSession::start` and the `get_preset` Tauri command to materialize
/// the full body from a metadata row.
///
/// Presets authored before the preprocessing-pipeline redesign are migrated
/// on the fly (see the file-private `migrate_legacy_pipeline`) so old on-disk
/// bodies keep loading.
pub fn load_from_disk(file_path: &Path) -> Result<Preset, PresetError> {
    let bytes = std::fs::read(file_path).map_err(|e| PresetError::IoError {
        path: file_path.to_path_buf(),
        source: e,
    })?;
    let mut value =
        serde_json::from_slice::<Value>(&bytes).map_err(|e| PresetError::InvalidJson {
            path: file_path.to_path_buf(),
            source: e,
        })?;
    migrate_legacy_pipeline(&mut value);
    serde_json::from_value::<Preset>(value).map_err(|e| PresetError::InvalidJson {
        path: file_path.to_path_buf(),
        source: e,
    })
}

/// Rewrites legacy `preprocessing` steps into the current taxonomy in place.
///
/// | legacy                                   | current                                            |
/// |------------------------------------------|----------------------------------------------------|
/// | `identity`                               | dropped (a no-op has no place in a builder)        |
/// | `grayscale`                              | unchanged                                          |
/// | `auto_upscale{min_w,min_h,interpolation}`| `resize{mode:auto,…}`                              |
/// | `binarize{threshold}`                    | `threshold{method:fixed{value},invert:false}`      |
///
/// Unknown / already-current step kinds pass through untouched.
pub fn migrate_legacy_pipeline(value: &mut Value) {
    let Some(rois) = value.get_mut("rois").and_then(Value::as_array_mut) else {
        return;
    };
    for roi in rois {
        let Some(steps) = roi.get_mut("preprocessing").and_then(Value::as_array_mut) else {
            continue;
        };
        let migrated: Vec<Value> = steps.drain(..).filter_map(migrate_step).collect();
        *steps = migrated;
    }
}

fn migrate_step(step: Value) -> Option<Value> {
    let kind = step.get("kind").and_then(Value::as_str)?;
    match kind {
        "identity" => None,
        "auto_upscale" => {
            let min_width = step.get("min_width").cloned().unwrap_or(Value::from(128));
            let min_height = step.get("min_height").cloned().unwrap_or(Value::from(32));
            let interpolation = step
                .get("interpolation")
                .and_then(Value::as_str)
                .filter(|s| matches!(*s, "nearest" | "bilinear" | "bicubic" | "lanczos"))
                .unwrap_or("bilinear");
            Some(serde_json::json!({
                "kind": "resize",
                "mode": { "mode": "auto", "min_width": min_width, "min_height": min_height },
                "interpolation": interpolation,
            }))
        }
        "binarize" => {
            let value = step.get("threshold").cloned().unwrap_or(Value::from(128));
            Some(serde_json::json!({
                "kind": "threshold",
                "method": { "method": "fixed", "value": value },
                "invert": false,
            }))
        }
        _ => Some(step),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{PreprocessingStep, ResizeMode, ThresholdMethod};

    fn migrated_steps(preprocessing: Value) -> Vec<PreprocessingStep> {
        let mut value = serde_json::json!({
            "rois": [{
                "name": "roi",
                "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
                "preprocessing": preprocessing,
            }]
        });
        migrate_legacy_pipeline(&mut value);
        let steps = &value["rois"][0]["preprocessing"];
        serde_json::from_value(steps.clone()).unwrap()
    }

    #[test]
    fn drops_identity() {
        let steps = migrated_steps(serde_json::json!([{ "kind": "identity" }]));
        assert!(steps.is_empty());
    }

    #[test]
    fn keeps_grayscale() {
        let steps = migrated_steps(serde_json::json!([{ "kind": "grayscale" }]));
        assert_eq!(steps, vec![PreprocessingStep::Grayscale]);
    }

    #[test]
    fn maps_auto_upscale_to_resize() {
        let steps = migrated_steps(serde_json::json!([{
            "kind": "auto_upscale",
            "min_width": 96,
            "min_height": 40,
            "interpolation": "bicubic",
        }]));
        assert_eq!(
            steps,
            vec![PreprocessingStep::Resize {
                mode: ResizeMode::Auto {
                    min_width: 96,
                    min_height: 40,
                },
                interpolation: gr_core::Interpolation::Bicubic,
            }]
        );
    }

    #[test]
    fn maps_binarize_to_fixed_threshold() {
        let steps = migrated_steps(serde_json::json!([{ "kind": "binarize", "threshold": 200 }]));
        assert_eq!(
            steps,
            vec![PreprocessingStep::Threshold {
                method: ThresholdMethod::Fixed { value: 200 },
                invert: false,
            }]
        );
    }

    #[test]
    fn preserves_order_and_current_steps() {
        let steps = migrated_steps(serde_json::json!([
            { "kind": "grayscale" },
            { "kind": "identity" },
            { "kind": "binarize", "threshold": 128 },
        ]));
        assert_eq!(
            steps,
            vec![
                PreprocessingStep::Grayscale,
                PreprocessingStep::Threshold {
                    method: ThresholdMethod::Fixed { value: 128 },
                    invert: false,
                },
            ]
        );
    }
}
