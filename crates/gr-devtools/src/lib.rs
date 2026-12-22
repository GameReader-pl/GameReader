//! `gr-devtools` — developer-only tooling for building and validating voice
//! packs. Lives in its own crate so the runtime library never depends on
//! dev-tool I/O, and so the wizard can be iterated on without recompiling
//! `gr-library`.
//!
//! Consumers are the `Generator paczki` wizard under
//! `src/routes/developer/pack-builder` (the `pack_builder` and `pack_validate`
//! commands in `crates/gr-tauri/src/commands/pack_builder.rs`) and the
//! `Generator indeksu` page under `src/routes/developer/index-generator` (the
//! `pack_zip` command in `crates/gr-tauri/src/commands/index_generator.rs`).

mod fs_util;
mod pack_authoring;
mod pack_builder;
mod pack_validate;
mod pack_zip;

pub use pack_authoring::{
    clip_stage_stats, import_pack_clips, import_thread_count, list_pack_clips, plan_audio_import,
    read_pack_settings, read_pack_subtitles, read_subtitles_from_path, remove_pack_clip,
    reset_clip_stage_stats, set_pack_cover, subtitles_from_lines, write_pack_manifest,
    write_pack_settings, write_pack_subtitles, AudioImportOptions, AudioImportPlan,
    AudioMappingMode, AudioMappingPreview, AudioScanSummary, ClipImportItem, ClipImportOutcome,
    ClipImportResult, ClipImportTimings, ClipStageStats, CoverCrop, CoverFormat,
    ImportProgressCallback, PackAuthoringError, PackManifestInput, SubtitleEntryDto, UnmatchedClip,
};
pub use pack_builder::{build_pack_from_dir, PackBuildError, PackBuildOutput, ProgressCallback};
pub use pack_validate::{
    summarize_pack_dir, validate_pack_dir, validate_pack_dir_with_progress, ManifestSummary,
    PackFolderSummary, PackIssue, PackValidationReport, ValidationProgressCallback,
};
pub use pack_zip::{summarize_pack_zip, PackZipError, PackZipSummary};
