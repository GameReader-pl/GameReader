//! Tauri commands for the per-pack settings page: reads/writes the user's
//! own overrides for an installed pack, layered against the pack author's
//! `settings.json` / `preset.json` (see `gr-core::settings::pack_settings_layers`
//! and `crate::commands::session::merge_pack_settings`, which apply the same
//! layering at session start).

use gr_core::{
    effective, effective_sound, layer_pack_settings, PackIdentity, PackOverrideSection,
    PackOverrides, PackSettingsView, Preset, VoicePack, VoicePackId, VoicePackSettings,
};
use gr_db::Database;
use tauri::{AppHandle, State};

use crate::error::command_error;

async fn load_pack(
    db: &Database,
    app: &AppHandle,
    pack_id: VoicePackId,
) -> Result<VoicePack, String> {
    let mut pack = db
        .voice_packs()
        .find_by_id(pack_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| format!("voice pack {pack_id} not found"))?;
    let root = crate::library_paths::library_root(app, db).await?;
    tokio::task::spawn_blocking(move || {
        gr_library::reload_pack_author_settings(&root, &mut pack).map_err(command_error)?;
        Ok(pack)
    })
    .await
    .map_err(command_error)?
}

async fn build_view(
    db: &Database,
    pack: &VoicePack,
    overrides: &PackOverrides,
) -> Result<PackSettingsView, String> {
    let global = db.settings().load_all().await.map_err(command_error)?;
    let layered = layer_pack_settings(pack.settings.as_ref(), overrides.settings.as_ref());
    Ok(PackSettingsView {
        author: pack.settings.clone().unwrap_or_default(),
        user: overrides.settings.clone().unwrap_or_default(),
        effective_sound: effective_sound(&global.sound, layered.sound.as_ref()),
        effective_ocr: effective(&global.ocr, layered.ocr.as_ref()),
        hook_match_strategy: layered
            .hook
            .as_ref()
            .and_then(|h| h.match_strategy)
            .unwrap_or_default(),
        has_preset_override: overrides.preset.is_some(),
        effective_preset: overrides.preset.clone().or_else(|| pack.preset.clone()),
    })
}

/// Drops fields that are redundant with the pack author's own
/// `settings.json` (see [`VoicePackSettings::drop_redundant`]) and returns
/// `None` once nothing is left to override — picking the same value the pack
/// already ships with is not a real override, and storing it anyway would
/// badge it "Twoje" on the settings page.
fn resolve_settings_override(
    mut settings: VoicePackSettings,
    pack_settings: Option<&VoicePackSettings>,
) -> Option<VoicePackSettings> {
    settings.drop_redundant(pack_settings);
    (!settings.is_empty()).then_some(settings)
}

/// `None` when the edited preset is identical to the pack's own — storing an
/// override that changes nothing would badge the ROI editor "Twoje" for no
/// reason and would survive a pack update that legitimately changes the
/// author's preset.
fn resolve_preset_override(preset: Preset, pack_preset: Option<&Preset>) -> Option<Preset> {
    (pack_preset != Some(&preset)).then_some(preset)
}

/// Clears the requested `section` of `overrides`, reverting those fields to
/// the pack author's value (or the domain default). Pure core of
/// [`reset_pack_overrides`], split out so the section-clearing logic can be
/// tested without a database.
fn apply_reset_section(
    mut overrides: PackOverrides,
    section: PackOverrideSection,
) -> PackOverrides {
    match section {
        PackOverrideSection::All => {
            overrides = PackOverrides::default();
        }
        PackOverrideSection::Preset => {
            overrides.preset = None;
        }
        PackOverrideSection::Sound | PackOverrideSection::Ocr | PackOverrideSection::Hook => {
            if let Some(mut settings) = overrides.settings.take() {
                match section {
                    PackOverrideSection::Sound => settings.sound = None,
                    PackOverrideSection::Ocr => settings.ocr = None,
                    PackOverrideSection::Hook => settings.hook = None,
                    PackOverrideSection::All | PackOverrideSection::Preset => unreachable!(),
                }
                overrides.settings = (!settings.is_empty()).then_some(settings);
            }
        }
    }
    overrides
}

/// Loads the settings view (author layer, user layer, and both effective
/// values) for an installed pack.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(db, app))]
pub async fn get_pack_settings_view(
    db: State<'_, Database>,
    app: AppHandle,
    pack_id: VoicePackId,
) -> Result<PackSettingsView, String> {
    let pack = load_pack(&db, &app, pack_id).await?;
    let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let overrides = db
        .pack_overrides()
        .load(identity)
        .await
        .map_err(command_error)?;
    build_view(&db, &pack, &overrides).await
}

/// Saves the user's sound/OCR/HOOK overrides for a pack (a full replacement
/// of the `settings` section — the frontend sends the whole edited
/// `VoicePackSettings`, matching the `settings.json` shape pack authors use).
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(db, app, settings))]
pub async fn update_pack_settings_override(
    db: State<'_, Database>,
    app: AppHandle,
    pack_id: VoicePackId,
    settings: VoicePackSettings,
) -> Result<PackSettingsView, String> {
    settings.validate().map_err(command_error)?;
    let pack = load_pack(&db, &app, pack_id).await?;
    let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let mut overrides = db
        .pack_overrides()
        .load(identity)
        .await
        .map_err(command_error)?;
    overrides.settings = resolve_settings_override(settings, pack.settings.as_ref());
    let saved = db
        .pack_overrides()
        .save(identity, overrides)
        .await
        .map_err(command_error)?;
    build_view(&db, &pack, &saved).await
}

/// Replaces the pack's ROI preset wholesale with the user's edited version.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(db, app, preset))]
pub async fn update_pack_preset_override(
    db: State<'_, Database>,
    app: AppHandle,
    pack_id: VoicePackId,
    preset: Preset,
) -> Result<(), String> {
    preset.validate().map_err(command_error)?;
    let pack = load_pack(&db, &app, pack_id).await?;
    let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let mut overrides = db
        .pack_overrides()
        .load(identity)
        .await
        .map_err(command_error)?;
    overrides.preset = resolve_preset_override(preset, pack.preset.as_ref());
    db.pack_overrides()
        .save(identity, overrides)
        .await
        .map_err(command_error)?;
    Ok(())
}

/// Clears one section (or all) of the user's overrides for a pack, reverting
/// those fields to the pack author's value (or the domain default).
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(db, app))]
pub async fn reset_pack_overrides(
    db: State<'_, Database>,
    app: AppHandle,
    pack_id: VoicePackId,
    section: PackOverrideSection,
) -> Result<PackSettingsView, String> {
    let pack = load_pack(&db, &app, pack_id).await?;
    let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let overrides = db
        .pack_overrides()
        .load(identity)
        .await
        .map_err(command_error)?;
    let overrides = apply_reset_section(overrides, section);

    let saved = db
        .pack_overrides()
        .save(identity, overrides)
        .await
        .map_err(command_error)?;
    build_view(&db, &pack, &saved).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{
        HookMatchStrategy, MultiLineTracking, Name, PackHookOverrides, PackSoundOverrides,
        RoiPreset, TtsEngine, Version, VoicePackId,
    };
    use gr_db::Database;

    fn sample_pack(settings: Option<VoicePackSettings>, preset: Option<Preset>) -> VoicePack {
        VoicePack {
            id: VoicePackId::new(),
            manifest_id: *VoicePackId::new().as_uuid(),
            name: Name::new("Test Pack".to_string()),
            version: Version::parse("1.0.0").unwrap(),
            author: "tester".to_string(),
            tts_engine: TtsEngine::new("dummy".to_string()),
            zip_size_bytes: 1024,
            checksum: "deadbeef".to_string(),
            file_path: "voice-packs/test.zip".to_string(),
            settings,
            preset,
            plugin: None,
            cover_path: None,
            description: None,
            locale: None,
            tts_voice: None,
            requirements: vec![],
            subtitle_language: None,
        }
    }

    fn sample_preset(roi_name: &str) -> Preset {
        let mut preset = Preset::default();
        preset.rois[0].name = roi_name.to_owned();
        preset
    }

    // -- resolve_settings_override -----------------------------------------

    #[test]
    fn settings_override_dropped_entirely_when_it_matches_the_author() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.2),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        let picked_same = author.clone();
        assert_eq!(resolve_settings_override(picked_same, Some(&author)), None);
    }

    #[test]
    fn settings_override_kept_when_it_differs_from_the_author() {
        let author = VoicePackSettings::default();
        let user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.4),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        let resolved = resolve_settings_override(user.clone(), Some(&author)).unwrap();
        assert_eq!(resolved, user);
    }

    #[test]
    fn settings_override_with_no_author_layer_is_kept_as_is() {
        let user = VoicePackSettings {
            sound: None,
            ocr: None,
            hook: Some(PackHookOverrides {
                match_strategy: Some(HookMatchStrategy::WholeText),
            }),
        };
        let resolved = resolve_settings_override(user.clone(), None).unwrap();
        assert_eq!(resolved, user);
    }

    #[test]
    fn empty_settings_override_resolves_to_none() {
        assert_eq!(
            resolve_settings_override(VoicePackSettings::default(), None),
            None
        );
    }

    // -- resolve_preset_override --------------------------------------------

    #[test]
    fn preset_identical_to_author_is_not_stored_as_an_override() {
        let preset = sample_preset("subtitle-bottom");
        assert_eq!(resolve_preset_override(preset.clone(), Some(&preset)), None);
    }

    #[test]
    fn preset_differing_from_author_is_kept() {
        let author = sample_preset("subtitle-bottom");
        let edited = sample_preset("subtitle-top");
        let resolved = resolve_preset_override(edited.clone(), Some(&author)).unwrap();
        assert_eq!(resolved, edited);
    }

    #[test]
    fn preset_kept_when_pack_has_no_author_preset() {
        let edited = sample_preset("subtitle-bottom");
        let resolved = resolve_preset_override(edited.clone(), None).unwrap();
        assert_eq!(resolved, edited);
    }

    // -- apply_reset_section --------------------------------------------------

    fn full_overrides() -> PackOverrides {
        PackOverrides {
            settings: Some(VoicePackSettings {
                sound: Some(PackSoundOverrides {
                    playback_speed: Some(1.3),
                    max_catch_up_speed: None,
                }),
                ocr: None,
                hook: Some(PackHookOverrides {
                    match_strategy: Some(HookMatchStrategy::StartsWith),
                }),
            }),
            preset: Some(sample_preset("subtitle-bottom")),
        }
    }

    #[test]
    fn reset_all_clears_every_section() {
        let reset = apply_reset_section(full_overrides(), PackOverrideSection::All);
        assert_eq!(reset, PackOverrides::default());
    }

    #[test]
    fn reset_preset_only_clears_the_preset() {
        let reset = apply_reset_section(full_overrides(), PackOverrideSection::Preset);
        assert!(reset.preset.is_none());
        assert!(reset.settings.is_some());
    }

    #[test]
    fn reset_sound_clears_only_the_sound_section() {
        let reset = apply_reset_section(full_overrides(), PackOverrideSection::Sound);
        let settings = reset.settings.expect("hook override still present");
        assert!(settings.sound.is_none());
        assert!(settings.hook.is_some());
        assert!(reset.preset.is_some());
    }

    #[test]
    fn reset_hook_drops_settings_entirely_once_nothing_is_left() {
        // `full_overrides` has only `sound` + `hook` populated (no `ocr`), so
        // clearing `hook` leaves an empty `VoicePackSettings` that must be
        // dropped to `None` rather than persisted as an empty object.
        let mut overrides = full_overrides();
        overrides.settings.as_mut().unwrap().sound = None;
        let reset = apply_reset_section(overrides, PackOverrideSection::Hook);
        assert!(reset.settings.is_none());
    }

    #[test]
    fn reset_ocr_on_overrides_without_a_settings_section_is_a_no_op() {
        let overrides = PackOverrides {
            settings: None,
            preset: Some(sample_preset("subtitle-bottom")),
        };
        let reset = apply_reset_section(overrides.clone(), PackOverrideSection::Ocr);
        assert_eq!(reset, overrides);
    }

    // -- build_view -----------------------------------------------------------

    #[tokio::test]
    async fn build_view_falls_back_to_global_settings_with_no_overrides() {
        let db = Database::open_memory().await.unwrap();
        let pack = sample_pack(None, None);
        let view = build_view(&db, &pack, &PackOverrides::default())
            .await
            .unwrap();
        let global = db.settings().load_all().await.unwrap();
        assert_eq!(view.effective_sound, global.sound);
        assert_eq!(view.effective_ocr, global.ocr);
        assert_eq!(view.hook_match_strategy, HookMatchStrategy::default());
        assert!(!view.has_preset_override);
        assert_eq!(view.effective_preset, None);
        assert_eq!(view.author, VoicePackSettings::default());
        assert_eq!(view.user, VoicePackSettings::default());
    }

    #[tokio::test]
    async fn build_view_layers_author_and_user_sound_overrides() {
        let db = Database::open_memory().await.unwrap();
        let author_settings = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.1),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        let pack = sample_pack(Some(author_settings.clone()), None);
        let user_settings = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: None,
                max_catch_up_speed: Some(1.6),
            }),
            ocr: None,
            hook: Some(PackHookOverrides {
                match_strategy: Some(HookMatchStrategy::WholeText),
            }),
        };
        let overrides = PackOverrides {
            settings: Some(user_settings.clone()),
            preset: None,
        };
        let view = build_view(&db, &pack, &overrides).await.unwrap();
        // The author's playback_speed survives because the user override
        // only set max_catch_up_speed — this is the section-wise layering
        // `layer_pack_settings` performs, not a full replace.
        assert_eq!(view.effective_sound.playback_speed, 1.1);
        assert_eq!(view.effective_sound.max_catch_up_speed, 1.6);
        assert_eq!(view.hook_match_strategy, HookMatchStrategy::WholeText);
        assert_eq!(view.author, author_settings);
        assert_eq!(view.user, user_settings);
    }

    #[tokio::test]
    async fn build_view_reports_preset_override_state() {
        let db = Database::open_memory().await.unwrap();
        let author_preset = sample_preset("subtitle-bottom");
        let pack = sample_pack(None, Some(author_preset.clone()));

        // No override: effective preset falls back to the pack's own.
        let view = build_view(&db, &pack, &PackOverrides::default())
            .await
            .unwrap();
        assert!(!view.has_preset_override);
        assert_eq!(view.effective_preset, Some(author_preset));

        // User override present: it wins and is flagged.
        let user_preset = sample_preset("subtitle-top");
        let overrides = PackOverrides {
            settings: None,
            preset: Some(user_preset.clone()),
        };
        let view = build_view(&db, &pack, &overrides).await.unwrap();
        assert!(view.has_preset_override);
        assert_eq!(view.effective_preset, Some(user_preset));
    }

    // Sanity check that the RoiPreset/MultiLineTracking imports above are
    // actually exercised, keeping the sample-preset builder realistic
    // relative to what a pack author can ship.
    #[test]
    fn sample_preset_roi_uses_default_multi_line_tracking_when_enabled() {
        let mut preset = sample_preset("subtitle-bottom");
        preset.rois[0].multi_line = Some(MultiLineTracking::default());
        assert!(preset.validate().is_ok());
        let roi: &RoiPreset = &preset.rois[0];
        assert!(roi.multi_line.is_some());
    }
}
