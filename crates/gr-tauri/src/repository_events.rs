use gr_core::RepositoryId;
use serde::Serialize;
use specta::Type;
use tauri_specta::Event;
use uuid::Uuid;

/// Emitted while an artifact (voice pack / preset / plugin) is downloading so the
/// Library page can render a progress bar. `total` is absent when the server does
/// not advertise a content length.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct ArtifactDownloadProgress {
    pub repository_id: RepositoryId,
    pub entry_id: Uuid,
    // u64 isn't exportable by specta-typescript; f64 is lossless for these sizes.
    #[specta(type = f64)]
    pub downloaded: u64,
    #[specta(type = Option<f64>)]
    pub total: Option<u64>,
}

/// Emitted after a repository's catalog has been refreshed (e.g. by the
/// background startup refresh) so the UI can reload affected views.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct RepositoryRefreshed {
    pub repository_id: RepositoryId,
}
