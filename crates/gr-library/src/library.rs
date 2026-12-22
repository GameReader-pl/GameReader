use std::path::{Path, PathBuf};

use gr_core::{VoicePack, VoicePackError, VoicePackRepository};

#[derive(Debug)]
pub struct VoicePackLibrary<R: VoicePackRepository> {
    pub(crate) dir: PathBuf,
    pub(crate) repo: R,
}

impl<R: VoicePackRepository> VoicePackLibrary<R> {
    pub fn new(dir: impl Into<PathBuf>, repo: R) -> Self {
        Self {
            dir: dir.into(),
            repo,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub async fn list(&self) -> Result<Vec<VoicePack>, VoicePackError> {
        self.repo.list().await
    }
}
