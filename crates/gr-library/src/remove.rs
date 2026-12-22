use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use gr_core::{VoicePackError, VoicePackId, VoicePackRepository};

use crate::import::io_error;
use crate::library::VoicePackLibrary;

impl<R: VoicePackRepository> VoicePackLibrary<R> {
    #[tracing::instrument(skip(self), err)]
    pub async fn remove(&self, id: VoicePackId) -> Result<(), VoicePackError> {
        // Resolve the on-disk location before deleting the row.
        let file_path = self.repo.find_by_id(id).await?.map(|pack| pack.file_path);
        self.repo.delete(id).await?;

        let Some(rel) = file_path else {
            return Ok(());
        };
        let zip_path = self.dir().join(&rel);

        // Both install layouts (`library/local/voice-packs/<id>/…` and
        // `library/<repo>/voice-packs/<entry>/…`) give each install its own leaf
        // folder, so it can be removed whole (zip + extracted `plugin.dll` +
        // `images/`). Only the legacy flat `voice-packs/<id>.zip` layout shares
        // its parent directory across packs, so that case removes just the file.
        let is_own_folder = zip_path
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name != "voice-packs");
        let target = if is_own_folder {
            zip_path.parent().expect("checked above").to_path_buf()
        } else {
            zip_path
        };

        // Packs run up to ~8 GB, so the recursive delete can take a while —
        // run it on the blocking pool rather than stalling a Tokio worker.
        tokio::task::spawn_blocking(move || remove_ignoring_missing(&target, is_own_folder))
            .await
            .expect("blocking remove task panicked")
    }
}

fn remove_ignoring_missing(path: &Path, is_dir: bool) -> Result<(), VoicePackError> {
    let result = if is_dir {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(path, e)),
    }
}
