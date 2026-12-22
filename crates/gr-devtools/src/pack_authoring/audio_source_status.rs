use std::path::{Path, PathBuf};

pub(super) struct SourceStatus {
    pub exists: bool,
    pub current: bool,
    pub fingerprint: String,
}

impl SourceStatus {
    pub fn read(source: &Path, dest: Option<PathBuf>) -> Result<Self, String> {
        let source = source.metadata().map_err(|e| e.to_string())?;
        let dest = dest.and_then(|path| path.metadata().ok());
        let current = dest.as_ref().is_some_and(|dest| {
            dest.len() > 0
                && matches!((dest.modified(), source.modified()), (Ok(d), Ok(s)) if d >= s)
        });
        let fingerprint = format!(
            "{}:{:?}:{:?}",
            source.len(),
            source.modified(),
            dest.as_ref().map(|m| (m.len(), m.modified()))
        );
        Ok(Self {
            exists: dest.is_some(),
            current,
            fingerprint,
        })
    }
}
