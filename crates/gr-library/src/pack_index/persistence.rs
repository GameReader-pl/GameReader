use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use gr_core::SessionError;

use super::{codec, LoadedIndex, SidecarIndex};

impl SidecarIndex {
    /// Missing, damaged or incompatible caches are rebuilt from the ZIP.
    pub fn read(path: &Path, language: Option<&str>) -> Result<Option<LoadedIndex>, SessionError> {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SessionError::Load(format!("{}: {e}", path.display()))),
        };
        // Reject every older format before allocating its payload. The caller
        // rebuilds from the installed ZIP and replaces the cache on success.
        let mut magic = [0; 4];
        if let Err(e) = file.read_exact(&mut magic) {
            return if e.kind() == io::ErrorKind::UnexpectedEof {
                Ok(None)
            } else {
                Err(SessionError::Load(format!("{}: {e}", path.display())))
            };
        }
        if &magic != codec::MAGIC {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| SessionError::Load(format!("{}: {e}", path.display())))?;
        let Some(payload) = codec::decode(&bytes) else {
            return Ok(None);
        };
        drop(bytes);
        Ok(Self::load_payload(&payload, language))
    }

    fn load_payload(payload: &[u8], language: Option<&str>) -> Option<LoadedIndex> {
        let (index, rest): (SidecarIndex<&str>, _) = postcard::take_from_bytes(payload).ok()?;
        if !rest.is_empty()
            || index.language.as_deref() != language
            || !index.audio.valid(&index.subtitles)
        {
            return None;
        }
        Some(index.into_loaded())
    }

    /// Publish a complete cache atomically, using a distinct file per writer.
    pub fn write(&self, path: &Path) -> Result<(), SessionError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let io_error = |e| SessionError::Load(format!("{}: {e}", path.display()));
        let payload = postcard::to_allocvec(self)
            .map_err(|e| SessionError::Load(format!("serialize pack index: {e}")))?;
        let bytes = codec::encode(&payload).map_err(io_error)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("gri.{}.{seq}.tmp", std::process::id()));
        fs::write(&tmp, bytes)
            .and_then(|()| fs::rename(&tmp, path))
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                io_error(e)
            })
    }
}
