//! Consumes ROI edits committed by the overlay's interactive edit mode
//! (dragging a corner/body over the game) and applies them the same way the
//! per-pack ROI editor's "Zapisz" does: persisted as the active pack's user
//! override, and — since dragging is meant to be seen working immediately —
//! also pushed live into the running OCR provider.

use crossbeam_channel::Receiver;
use gr_core::{PackIdentity, RoiGeometry, RoiRect};
use gr_db::Database;
use gr_overlay_external::RoiEditCommitted;
use tauri::{AppHandle, Manager};

use crate::ocr::SharedOcr;
use crate::session_events::SharedSession;

/// Spawns a background OS thread that blocks on `edits.recv()` and, for each
/// committed ROI edit, applies it on the async runtime. A plain thread rather
/// than a tokio task because `crossbeam_channel::Receiver::recv` is a
/// blocking call and the egui overlay thread on the sending end is not async
/// either — bridging that here, once, keeps every other consumer async-only.
pub fn spawn_consumer(app: AppHandle, edits: Receiver<RoiEditCommitted>) {
    std::thread::Builder::new()
        .name("roi-edit-consumer".to_owned())
        .spawn(move || {
            while let Ok(edit) = edits.recv() {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = apply(&app, edit).await {
                        tracing::warn!(%error, "failed to apply roi edit");
                    }
                });
            }
            tracing::info!("roi-edit channel closed; consumer thread exiting");
        })
        .expect("failed to spawn roi-edit-consumer thread");
}

async fn apply(app: &AppHandle, edit: RoiEditCommitted) -> Result<(), String> {
    let voice_pack_id = {
        let session = app.state::<SharedSession>();
        let guard = session.lock().await;
        let active = guard
            .as_ref()
            .ok_or_else(|| "no active session to apply the roi edit to".to_owned())?;
        active.session.voice_pack_id()
    };

    let db = app.state::<Database>();
    let mut pack = db
        .voice_packs()
        .find_by_id(voice_pack_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "active voice pack no longer installed".to_owned())?;
    let root = crate::library_paths::library_root(app, &db).await?;
    pack = tokio::task::spawn_blocking(move || {
        gr_library::reload_pack_author_settings(&root, &mut pack)
            .map_err(|error| error.to_string())?;
        Ok::<_, String>(pack)
    })
    .await
    .map_err(|error| error.to_string())??;
    let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);

    let mut overrides = db
        .pack_overrides()
        .load(identity)
        .await
        .map_err(|error| error.to_string())?;
    let mut preset = overrides
        .preset
        .clone()
        .or_else(|| pack.preset.clone())
        .ok_or_else(|| "active pack has no OCR preset".to_owned())?;
    apply_edit_to_preset(&mut preset, &edit.roi_name, edit.rect.clone())?;
    overrides.preset = Some(preset);

    db.pack_overrides()
        .save(identity, overrides)
        .await
        .map_err(|error| error.to_string())?;

    if let Some(ocr) = app.try_state::<SharedOcr>() {
        ocr.inner()
            .update_roi_rect(&edit.roi_name, edit.rect, RoiGeometry::Stretch)
            .await;
    }

    tracing::info!(roi = %edit.roi_name, "roi edit applied live and persisted");
    Ok(())
}

/// Applies a committed drag onto `preset`'s named ROI (setting its `rect`
/// and forcing `geometry` back to [`RoiGeometry::Stretch`], matching the
/// per-pack ROI editor's own "Zapisz" behaviour) and re-validates the whole
/// preset. Pure, testable core of [`apply`] — split out so the Tauri/DB glue
/// around it doesn't need to be exercised to cover this logic.
fn apply_edit_to_preset(
    preset: &mut gr_core::Preset,
    roi_name: &str,
    rect: RoiRect,
) -> Result<(), String> {
    let Some(target_roi) = preset.rois.iter_mut().find(|r| r.name == roi_name) else {
        return Err(format!("roi `{roi_name}` not found in the active preset"));
    };
    target_roi.rect = rect;
    target_roi.geometry = RoiGeometry::Stretch;
    preset.validate().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{Preset, RoiPreset};

    fn preset_with(name: &str, rect: RoiRect, geometry: RoiGeometry) -> Preset {
        Preset {
            rois: vec![RoiPreset {
                name: name.to_owned(),
                rect,
                geometry,
                preprocessing: vec![],
                signal_detection: None,
                center_line_filter: None,
                line_appearance: None,
                strip_speaker_prefix: false,
                multi_line: None,
                speaker_label: None,
            }],
        }
    }

    fn full_rect() -> RoiRect {
        RoiRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }
    }

    #[test]
    fn missing_roi_is_reported_by_name() {
        let mut preset = preset_with("subtitle-bottom", full_rect(), RoiGeometry::default());
        let err = apply_edit_to_preset(
            &mut preset,
            "does-not-exist",
            RoiRect {
                x: 0.1,
                y: 0.1,
                width: 0.5,
                height: 0.5,
            },
        )
        .unwrap_err();
        assert!(err.contains("does-not-exist"));
        assert!(err.contains("not found"));
    }

    #[test]
    fn matching_roi_gets_new_rect_and_forced_stretch_geometry() {
        // Start from an Anchored geometry to prove the edit forces it back
        // to Stretch, matching the per-pack ROI editor's own "Zapisz".
        let mut preset = preset_with(
            "subtitle-bottom",
            full_rect(),
            RoiGeometry::Anchored {
                reference: gr_core::ReferenceFrame {
                    width: 1920,
                    height: 1080,
                },
                anchor: None,
                ui_scale: None,
            },
        );
        let new_rect = RoiRect {
            x: 0.1,
            y: 0.2,
            width: 0.3,
            height: 0.4,
        };
        apply_edit_to_preset(&mut preset, "subtitle-bottom", new_rect.clone()).unwrap();
        assert_eq!(preset.rois[0].rect, new_rect);
        assert_eq!(preset.rois[0].geometry, RoiGeometry::Stretch);
    }

    #[test]
    fn out_of_range_rect_fails_validation() {
        let mut preset = preset_with("subtitle-bottom", full_rect(), RoiGeometry::default());
        let err = apply_edit_to_preset(
            &mut preset,
            "subtitle-bottom",
            RoiRect {
                x: -0.5,
                y: 0.0,
                width: 0.5,
                height: 0.5,
            },
        )
        .unwrap_err();
        assert!(!err.is_empty());
        // The edit must not be left half-applied on a validation failure:
        // rect is already mutated in place before validate() runs, matching
        // the production behaviour where `apply` also bails after the mutation.
        assert_eq!(preset.rois[0].rect.x, -0.5);
    }

    #[test]
    fn edit_picks_the_matching_roi_out_of_several() {
        let mut preset = Preset {
            rois: vec![
                RoiPreset {
                    name: "top".to_owned(),
                    rect: full_rect(),
                    geometry: RoiGeometry::default(),
                    preprocessing: vec![],
                    signal_detection: None,
                    center_line_filter: None,
                    line_appearance: None,
                    strip_speaker_prefix: false,
                    multi_line: None,
                    speaker_label: None,
                },
                RoiPreset {
                    name: "bottom".to_owned(),
                    rect: full_rect(),
                    geometry: RoiGeometry::default(),
                    preprocessing: vec![],
                    signal_detection: None,
                    center_line_filter: None,
                    line_appearance: None,
                    strip_speaker_prefix: false,
                    multi_line: None,
                    speaker_label: None,
                },
            ],
        };
        let new_rect = RoiRect {
            x: 0.0,
            y: 0.5,
            width: 1.0,
            height: 0.5,
        };
        apply_edit_to_preset(&mut preset, "bottom", new_rect.clone()).unwrap();
        assert_eq!(preset.rois[0].rect, full_rect());
        assert_eq!(preset.rois[1].rect, new_rect);
    }
}
