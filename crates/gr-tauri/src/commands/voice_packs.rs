use std::path::PathBuf;

use gr_core::{VoicePack, VoicePackId};
use gr_db::Database;
use gr_library::VoicePackLibrary;
use tauri::{AppHandle, State};

use crate::error::command_error;
use crate::image_data_url;
use crate::library_events::emit_library_changed;
use crate::library_paths::library_root;
use crate::pack_work::PackWork;
use crate::session_events::SharedSession;

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app))]
pub async fn list_voice_packs(
    state: State<'_, Database>,
    app: AppHandle,
) -> Result<Vec<VoicePack>, String> {
    let dir = library_root(&app, &state).await?;
    let lib = VoicePackLibrary::new(dir, state.voice_packs());
    let packs = lib.list().await.map_err(command_error)?;
    tracing::debug!(count = packs.len(), "listed voice packs");
    Ok(packs)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, pack_work))]
pub async fn import_voice_pack(
    state: State<'_, Database>,
    app: AppHandle,
    pack_work: State<'_, PackWork>,
    zip_path: PathBuf,
) -> Result<VoicePack, String> {
    let _work = pack_work.begin().await;
    let dir = library_root(&app, &state).await?;
    let lib = VoicePackLibrary::new(dir, state.voice_packs());
    let pack = lib.import_zip(&zip_path).await.map_err(command_error)?;
    emit_library_changed(&app);
    // Zip read/import finished: play a confirmation sound from `resources/sfx/`.
    crate::sfx::play_by_name(&app, "dowlondcomp", 0.7);
    Ok(pack)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, session, pack_work))]
pub async fn remove_voice_pack(
    state: State<'_, Database>,
    app: AppHandle,
    session: State<'_, SharedSession>,
    pack_work: State<'_, PackWork>,
    id: VoicePackId,
) -> Result<(), String> {
    ensure_not_active(&session, id).await?;
    let _work = pack_work.begin().await;
    let dir = library_root(&app, &state).await?;
    let lib = VoicePackLibrary::new(dir, state.voice_packs());
    lib.remove(id).await.map_err(command_error)?;
    emit_library_changed(&app);
    Ok(())
}

/// Refuses to remove a pack the active session is currently using. The
/// session keeps a read handle on its zip open (`ZipVoicePackLoader`) until
/// it stops, so deleting the pack out from under it fights the OS file lock
/// instead of erroring cleanly — surface a clear error up front rather than
/// leaving the caller to wait on that.
pub(crate) async fn ensure_not_active(
    session: &SharedSession,
    id: VoicePackId,
) -> Result<(), String> {
    let guard = session.lock().await;
    if guard
        .as_ref()
        .is_some_and(|game| game.session.voice_pack_id() == id)
    {
        return Err(
            "cannot remove a voice pack while its session is active — stop the session first"
                .to_owned(),
        );
    }
    Ok(())
}

/// Reads the pack's `subtitles.json` from the installed zip and returns the
/// set of language codes present in `text_<lang>` fields, with the preferred
/// default (pl → en → first available) moved to the front so callers can
/// just take index 0 instead of re-deriving the preference themselves.
/// Returns an empty list for legacy `text`-only subtitles.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app))]
pub async fn get_voice_pack_languages(
    state: State<'_, Database>,
    app: AppHandle,
    id: VoicePackId,
) -> Result<Vec<String>, String> {
    let pack = state
        .voice_packs()
        .find_by_id(id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| "voice pack not found".to_owned())?;
    let data_dir = library_root(&app, &state).await?;
    let zip_path = data_dir.join(&pack.file_path);
    // Cached beside the zip; a cold scan of a large pack takes seconds, so it
    // runs off the async runtime.
    tokio::task::spawn_blocking(move || gr_library::pack_languages(&zip_path))
        .await
        .map_err(|e| format!("voice pack languages task failed: {e}"))?
        .map_err(|e| e.to_string())
}

/// Reads a file from inside the voice-pack library (currently only used for
/// cover art) and returns it as a ready-to-use `data:` URL.
///
/// The frontend used to resolve these paths itself and hand them to Tauri's
/// asset protocol (`convertFileSrc`), which requires the absolute path to
/// match the app's configured filesystem scope. That scope is normally fine,
/// but it ties correct image loading to scope config matching wherever the
/// user has pointed the library — including drives/locations no one thought
/// to add explicitly. Reading the bytes directly here sidesteps that
/// entirely: a `#[tauri::command]` already has full filesystem access, no
/// scope involved, so this keeps working regardless of where the library
/// root has been moved to.
///
/// `rel_path` must be a library-relative path as stored on a `VoicePack` row
/// (e.g. `library/local/voice-packs/<id>/images/cover.jpg`); anything that
/// would escape the library root is rejected (see
/// [`image_data_url::ensure_contained`]). Returns `Ok(None)` for a missing file
/// (e.g. a pack with no cover) rather than an error, since that's an expected,
/// non-exceptional case.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app))]
pub async fn read_library_image(
    state: State<'_, Database>,
    app: AppHandle,
    rel_path: String,
) -> Result<Option<String>, String> {
    image_data_url::ensure_contained(&rel_path)?;
    let root = library_root(&app, &state).await?;
    image_data_url::read_as_data_url(&root.join(&rel_path)).await
}
