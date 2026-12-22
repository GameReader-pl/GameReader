use specta_typescript::Typescript;
use tauri_specta::{Builder, ErrorHandlingMode};

use crate::app_update::AppUpdateStatusChanged;
use crate::commands;
use crate::commands::library_path::LibraryMoveProgress;
use crate::library_events::LibraryChanged;
use crate::main_window::NavigateRequested;
use crate::overlay_status::OverlayStatusChanged;
use crate::pack_builder_events::{
    PackBuildProgress, PackImportProgress, PackPreviewEnded, PackScanProgress,
    PackValidationProgress,
};
use crate::repository_events::{ArtifactDownloadProgress, RepositoryRefreshed};
use crate::session_events::{
    ClipPlayed, PortalCaptureReleased, ProviderError, SessionEnded, SessionStarted,
    SessionStatusChanged, SubtitleDetected, VolumeChanged,
};
use crate::shortcuts::ShortcutsStatusChanged;

pub fn build_specta() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Throw)
        // Catalog entry shapes consumed by the in-app `Generator indeksu` tool.
        // They never cross a Tauri command boundary, so `.typ::<T>()` is how we
        // tell tauri-specta to include them in `src/lib/bindings.ts`.
        .typ::<gr_core::EntryMeta>()
        .typ::<gr_core::VoicePackEntry>()
        // Preset domain types now ride the editor/packaging commands and the
        // pack's embedded body.
        .typ::<gr_core::Preset>()
        .typ::<gr_core::EmbeddedPlugin>()
        .typ::<gr_core::RoiPreset>()
        .typ::<gr_core::RoiRect>()
        .typ::<gr_core::RoiGeometry>()
        .typ::<gr_core::RoiAnchor>()
        .typ::<gr_core::ReferenceFrame>()
        .typ::<gr_core::PixelRect>()
        .typ::<gr_core::PreprocessingStep>()
        .typ::<gr_core::SubtitleDetectionConfig>()
        .typ::<gr_core::CenterLineFilter>()
        .typ::<gr_core::CenterLineBand>()
        .typ::<gr_core::MultiLineTracking>()
        .typ::<gr_core::SubtitleSignal>()
        .typ::<gr_core::SignalCombinator>()
        .typ::<gr_core::settings::MatchStrategy>()
        .typ::<gr_core::VoicePackSettings>()
        .typ::<gr_core::settings::PackSoundOverrides>()
        .typ::<gr_core::settings::PackOcrOverrides>()
        .typ::<gr_core::settings::PackHookOverrides>()
        .typ::<gr_core::HookMatchStrategy>()
        .typ::<gr_core::PackSettingsView>()
        .typ::<gr_core::PackOverrideSection>()
        .typ::<gr_core::PlatformCapabilities>()
        .typ::<gr_core::ShortcutStatus>()
        .typ::<gr_core::OverlayOperationalStatus>()
        .typ::<gr_core::OverlayRuntimeState>()
        .typ::<gr_core::OverlayRecoveryAction>()
        // Typed repository mutation error returned by remove/set_enabled.
        .typ::<commands::repositories::RepositoryMutationError>()
        // Phase E — capture target picker types.
        .typ::<gr_core::CaptureTarget>()
        .typ::<gr_core::CaptureTargetInfo>()
        .typ::<gr_core::WindowInfo>()
        .typ::<gr_core::MonitorInfo>()
        .commands(tauri_specta::collect_commands![
            commands::greet::greet,
            commands::logging::log_event,
            commands::main_window::main_window_route_reached,
            commands::app_update::get_app_update_status,
            commands::app_update::check_for_app_update,
            commands::app_update::download_app_update,
            commands::app_update::install_app_update,
            commands::app_update::open_store_updates,
            commands::dev_preview::roi_preview::dev_capture_frame,
            commands::dev_preview::roi_preview::dev_capture_frame_for,
            commands::dev_preview::roi_preview::dev_load_image_file,
            commands::dev_preview::ocr_preview::dev_ocr_preview,
            commands::dev_preview::ocr_preview::dev_release_ocr_resources,
            commands::dev_preview::roi_preview::dev_roi_preview_from_image,
            commands::voice_packs::list_voice_packs,
            commands::voice_packs::import_voice_pack,
            commands::voice_packs::remove_voice_pack,
            commands::voice_packs::get_voice_pack_languages,
            commands::voice_packs::read_library_image,
            commands::pack_overrides::get_pack_settings_view,
            commands::pack_overrides::update_pack_settings_override,
            commands::pack_overrides::update_pack_preset_override,
            commands::pack_overrides::reset_pack_overrides,
            commands::settings::get_all_settings,
            commands::settings::list_audio_output_devices,
            commands::settings::update_system_settings,
            commands::settings::update_sound_settings,
            commands::settings::update_overlay_settings,
            commands::settings::update_developer_settings,
            commands::settings::update_shortcuts_settings,
            commands::shortcuts::get_shortcut_status,
            commands::shortcuts::retry_shortcut_registration,
            commands::library_path::get_library_path,
            commands::library_path::preview_library_move,
            commands::library_path::set_library_path,
            commands::library_path::reset_library_path,
            commands::presets::read_local_preset,
            commands::presets::write_local_preset,
            commands::pack_builder::validate_pack_dir,
            commands::pack_builder::read_pack_summary,
            commands::pack_builder::build_pack,
            commands::index_generator::summarize_pack_zip_file,
            commands::pack_authoring::write_pack_manifest,
            commands::pack_authoring::read_pack_settings,
            commands::pack_authoring::write_pack_settings,
            commands::pack_authoring::set_pack_cover,
            commands::pack_authoring::read_image_file,
            commands::pack_content::read_pack_subtitles,
            commands::pack_content::read_subtitles_file,
            commands::pack_content::write_pack_subtitles,
            commands::pack_content::subtitles_from_lines,
            commands::pack_content::list_pack_clips,
            commands::pack_content::remove_pack_clip,
            commands::pack_content::import_pack_clips,
            commands::pack_content::scan_audio_sources,
            commands::pack_content::transcode_audio_sources,
            commands::pack_content::preview_pack_clip,
            commands::pack_content::stop_pack_preview,
            commands::session::start_session,
            commands::session::stop_session,
            commands::session::dev_emit_subtitle,
            commands::session::get_session_state,
            commands::session_log::read_session_log,
            commands::session_log::open_session_log_in_explorer,
            commands::sfx::play_sfx,
            commands::overlay::get_overlay_status,
            commands::overlay::toggle_overlay,
            commands::capture_target::list_windows,
            commands::capture_target::list_monitors,
            commands::capture_target::list_capture_devices,
            commands::capture_target::get_capture_target_info,
            commands::capture_target::select_portal_capture_target,
            commands::capture_target::close_portal_capture_target,
            commands::capture_target_thumbnails::capture_target_thumbnails,
            commands::platform::get_platform_capabilities,
            commands::repositories::list_repositories,
            commands::repositories::add_repository,
            commands::repositories::remove_repository,
            commands::repositories::refresh_repository,
            commands::repositories::set_repository_enabled,
            commands::repositories::refresh_all_repositories,
            commands::repositories::query_discover,
            commands::repositories::list_library,
            commands::repositories::install_voice_pack_entry,
            commands::repositories::update_voice_pack_entry,
            commands::repositories::uninstall_voice_pack_entry,
        ])
        .events(tauri_specta::collect_events![
            SessionStatusChanged,
            SessionStarted,
            SessionEnded,
            PortalCaptureReleased,
            SubtitleDetected,
            ClipPlayed,
            ProviderError,
            VolumeChanged,
            ShortcutsStatusChanged,
            OverlayStatusChanged,
            AppUpdateStatusChanged,
            NavigateRequested,
            ArtifactDownloadProgress,
            RepositoryRefreshed,
            LibraryChanged,
            PackBuildProgress,
            PackValidationProgress,
            PackImportProgress,
            PackScanProgress,
            PackPreviewEnded,
            LibraryMoveProgress,
        ])
}

pub fn export_ts(out_path: &str) -> Result<(), Box<dyn std::error::Error>> {
    build_specta().export(
        Typescript::default()
            .header("// Generated by tauri-specta. Do not edit.\n/* eslint-disable */"),
        out_path,
    )?;
    Ok(())
}
