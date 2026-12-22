mod audio_fingerprint;
mod audio_options;
mod audio_scan;
mod audio_scan_types;
mod audio_source_status;
mod audio_sources;
mod clip_id;
mod clip_stats;
mod clips;
mod cover;
mod manifest_io;
mod natural_order;
mod resample;
mod settings_io;
mod silence;
mod subtitles_io;
mod types;

#[cfg(test)]
mod tests;

pub use clip_stats::{
    reset as reset_clip_stage_stats, snapshot as clip_stage_stats, Stats as ClipStageStats,
};
pub use clips::{
    import_pack_clips, import_thread_count, list_pack_clips, remove_pack_clip, ClipImportItem,
    ClipImportOutcome, ClipImportResult, ClipImportTimings, ImportProgressCallback,
};
pub use cover::set_pack_cover;
pub use manifest_io::write_pack_manifest;
pub use settings_io::{read_pack_settings, write_pack_settings};
pub use subtitles_io::{
    read_pack_subtitles, read_subtitles_from_path, subtitles_from_lines, write_pack_subtitles,
    SubtitleEntryDto,
};
pub use types::{CoverCrop, CoverFormat, PackAuthoringError, PackManifestInput};

pub use audio_options::{AudioImportOptions, AudioMappingMode};
pub use audio_scan::plan_audio_import;
pub use audio_scan_types::{AudioImportPlan, AudioMappingPreview, AudioScanSummary, UnmatchedClip};

#[cfg(test)]
mod audio_scan_tests;

#[cfg(test)]
mod silence_import_tests;
