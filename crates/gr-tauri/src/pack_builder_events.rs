use serde::Serialize;
use specta::Type;
use tauri_specta::Event;

/// Emitted while the pack builder streams a folder into a `.zip`. `done`
/// grows monotonically; `total` is the best-effort pre-flight estimate of
/// the included files' uncompressed bytes (zip metadata is added on top
/// during finalisation). `files_done` / `files_total` track pack entries
/// (manifest, subtitles, each audio clip, preset, settings, plugin, each image)
/// instead of bytes — the wizard renders both a byte progress bar and a
/// "N / M plików" label from the file counts.
///
/// `done` and `total` are exported as `f64` because tauri-specta forbids
/// `u64` payload types (multi-GB packs overflow JS's safe-integer range).
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct PackBuildProgress {
    #[specta(type = f64)]
    pub done: u64,
    #[specta(type = Option<f64>)]
    pub total: Option<u64>,
    pub files_done: u32,
    pub files_total: u32,
}

/// Emitted while [`crate::commands::pack_builder::validate_pack_dir`] runs
/// the audio/image header-sniff + symphonia deep-decode pass. `done` /
/// `total` are file counts (not bytes) — the cost scales with the number of
/// clip decodes. The wizard renders `done / total` as a progress bar during
/// the Validation step.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct PackValidationProgress {
    pub done: u32,
    pub total: u32,
}

/// Emitted while [`crate::commands::pack_content::import_pack_clips`] copies /
/// transcodes source audio into the pack's `audio/` folder. `done` / `total`
/// are clip counts; the wizard's Audio step renders `done / total` while an
/// import batch runs.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[allow(dead_code)]
pub struct PackImportProgress {
    pub done: u32,
    pub total: u32,
}

/// Emitted when the backend's clip preview finishes on its own, without an
/// explicit stop. The preview happens on the backend, so without this event
/// the Audio step's row would keep showing the stop button after the clip ran
/// out. `id` names the clip that ended, so a stale event cannot clear a newer
/// preview.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct PackPreviewEnded {
    pub id: String,
}

/// Emitted while
/// [`crate::commands::pack_content::import_pack_clips_from_paths`] walks the
/// picked folders looking for source audio, before any transcoding starts.
///
/// There is no `total`: the walk discovers the file count as it goes, and
/// pre-counting would mean walking the tree twice. The wizard shows this as
/// an indeterminate "scanning, N found" state, which matters because on a
/// 150k-file folder the scan is the phase that used to look like a freeze.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[allow(dead_code)]
pub struct PackScanProgress {
    /// Audio files seen so far.
    pub scanned: u32,
    /// Of those, how many matched a subtitle id.
    pub matched: u32,
}
