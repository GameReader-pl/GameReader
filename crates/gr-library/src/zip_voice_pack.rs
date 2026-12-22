use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

use async_trait::async_trait;
use gr_core::{
    LoadedVoicePack, SessionError, SubtitleId, SubtitlesFile, VoicePack, VoicePackId,
    VoicePackLoader,
};

use crate::pack_index::{self, ClipTable, SidecarIndex};

/// How many parsed packs to keep resident. Each cached pack holds only the
/// parsed subtitle index + clip table and one open file handle — never
/// the audio bytes — so a small LRU bound is plenty.
const MAX_CACHED_PACKS: usize = 3;

/// A parsed pack held in the loader's cache, keyed by its file's size + mtime so
/// a replaced pack file is detected and re-opened.
/// Cache key: pack id + selected subtitle language. The same zip with a
/// different language needs a different parsed index.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    id: VoicePackId,
    language: Option<String>,
}

#[derive(Debug)]
struct CachedPack {
    path: PathBuf,
    size: u64,
    mtime: SystemTime,
    last_use: u64,
    pack: Arc<ZipVoicePack>,
}

/// Loads voice packs from `{data_dir}/{pack.file_path}`. Rather than parsing the
/// zip's central directory on every load (tens of thousands of entries — the
/// old load-time + memory spike), the loader builds a compact **sidecar index**
/// once per pack (the private `pack_index` module) and thereafter just opens
/// the zip and reads that sidecar. The file handle is kept for the
/// [`ZipVoicePack`]'s lifetime so clips are read on demand by positioned reads
/// into it — packs can be many GB, so the bytes are never bulk-loaded.
///
/// Construct the loader **once** per app run and share it: the internal cache
/// returns the already-parsed `Arc` for later sessions on the same (unmodified)
/// pack file, making every start after the first near-instant. The sidecar makes
/// even a cold start (nothing cached in memory) fast once it has been built.
#[derive(Debug)]
pub struct ZipVoicePackLoader {
    /// App data directory; `pack.file_path` and the sidecar cache resolve against it.
    /// Behind a lock so the library path can be changed at runtime (see
    /// [`ZipVoicePackLoader::relocate`]) without tearing down and rebuilding
    /// every piece of state that holds an `Arc` to this loader.
    data_dir: RwLock<PathBuf>,
    cache: Arc<Mutex<HashMap<CacheKey, CachedPack>>>,
    /// Monotonic tick stamped on each use to drive LRU eviction.
    clock: Arc<AtomicU64>,
}

impl ZipVoicePackLoader {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: RwLock::new(data_dir.into()),
            cache: Arc::new(Mutex::new(HashMap::new())),
            clock: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Drop every cached pack, releasing the parsed indexes and closing the zip
    /// file handles. Called on session stop so idle RAM returns to baseline rather than
    /// holding up to the file-private `MAX_CACHED_PACKS` ceiling of subtitle
    /// indexes for the app's lifetime. The next session re-reads the pack (fast
    /// once its sidecar exists).
    pub fn clear(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.clear();
        }
    }

    /// Points every future load at `new_data_dir` and drops every cached pack —
    /// each holds an absolute path (and open file handle) resolved against the
    /// *old* root, so they'd otherwise keep serving stale locations (or fail
    /// outright once the old files are gone). Called after the voice-pack
    /// library has been physically moved to a new location while the app is
    /// running, so the next session start resolves packs correctly without
    /// requiring a restart.
    pub fn relocate(&self, new_data_dir: impl Into<PathBuf>) {
        if let Ok(mut guard) = self.data_dir.write() {
            *guard = new_data_dir.into();
        }
        self.clear();
    }

    fn data_dir(&self) -> PathBuf {
        // Poisoned-lock fallback: an empty path still lets `join` behave
        // sanely (it just resolves to the relative `file_path`), and any read
        // panic here would take down an in-progress session for no reason.
        self.data_dir
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl VoicePackLoader for ZipVoicePackLoader {
    async fn load(&self, pack: &VoicePack) -> Result<Arc<dyn LoadedVoicePack>, SessionError> {
        let id = pack.id;
        let language = pack.subtitle_language.clone();
        let path = self.data_dir().join(&pack.file_path);
        let sidecar_path = pack_index::sidecar_path_for_zip_language(&path, language.as_deref());
        let cache = Arc::clone(&self.cache);
        let clock = Arc::clone(&self.clock);
        let loaded = tokio::task::spawn_blocking(move || {
            load_cached(id, language, path, sidecar_path, &cache, &clock)
        })
        .await
        .map_err(|e| SessionError::Load(format!("voice pack load task failed: {e}")))??;
        Ok(loaded)
    }
}

/// Return the cached pack when the file's size + mtime are unchanged, otherwise
/// (re)open it, replace the cache entry, and LRU-evict down to the
/// file-private `MAX_CACHED_PACKS` ceiling. Entries whose backing file has
/// vanished are dropped.
fn load_cached(
    id: VoicePackId,
    language: Option<String>,
    path: PathBuf,
    sidecar_path: PathBuf,
    cache: &Mutex<HashMap<CacheKey, CachedPack>>,
    clock: &AtomicU64,
) -> Result<Arc<dyn LoadedVoicePack>, SessionError> {
    let key = CacheKey {
        id,
        language: language.clone(),
    };
    let meta = std::fs::metadata(&path)
        .map_err(|e| SessionError::Load(format!("{}: {e}", path.display())))?;
    let size = meta.len();
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

    {
        let mut guard = lock(cache)?;
        if let Some(entry) = guard.get_mut(&key) {
            if entry.size == size && entry.mtime == mtime {
                entry.last_use = clock.fetch_add(1, Ordering::Relaxed);
                return Ok(entry.pack.clone());
            }
        }
    }

    // Miss (new, changed on disk, or different language) — parse outside the lock, then install.
    let pack = Arc::new(open_pack(id, &path, &sidecar_path, language.as_deref())?);
    let mut guard = lock(cache)?;
    guard.insert(
        key,
        CachedPack {
            path,
            size,
            mtime,
            last_use: clock.fetch_add(1, Ordering::Relaxed),
            pack: Arc::clone(&pack),
        },
    );
    // Drop entries whose file disappeared, then cap by least-recently-used.
    guard.retain(|_, e| e.path.exists());
    while guard.len() > MAX_CACHED_PACKS {
        if let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, e)| e.last_use)
            .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest);
        } else {
            break;
        }
    }
    Ok(pack)
}

fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, SessionError> {
    m.lock()
        .map_err(|_| SessionError::Load("voice pack cache lock poisoned".to_owned()))
}

/// Open a pack: load its sidecar index (building + persisting it on first use),
/// then open the zip so clips can be read by positioned reads. No zip central
/// directory is parsed here once the sidecar exists.
fn open_pack(
    id: VoicePackId,
    path: &Path,
    sidecar_path: &Path,
    language: Option<&str>,
) -> Result<ZipVoicePack, SessionError> {
    let (subtitles, locations) = match SidecarIndex::read(sidecar_path, language)? {
        Some(loaded) => loaded,
        None => {
            let index = SidecarIndex::build_from_zip(path, language)?;
            // Persisting is best-effort: if the cache dir is unwritable the pack
            // still loads, it just rebuilds the sidecar next time.
            if let Err(e) = index.write(sidecar_path) {
                tracing::warn!(
                    error = %e,
                    path = %sidecar_path.display(),
                    "failed to persist voice pack index sidecar"
                );
            }
            index.into_loaded()
        }
    };

    // Memory diagnostics: report how much resident memory this loaded pack
    // accounts for (subtitle index + clip table), plus the on-disk
    // sidecar size, so an OCR session's RSS can be attributed across the pack,
    // the OCR models, and capture frames.
    let subtitle_bytes = subtitles.estimated_heap_bytes();
    let location_bytes = locations.heap_bytes();
    let sidecar_bytes = std::fs::metadata(sidecar_path)
        .map(|m| m.len())
        .unwrap_or(0);
    tracing::info!(
        entries = subtitles.entries.len(),
        clips = locations.len(),
        subtitle_index_kb = (subtitle_bytes / 1024) as u64,
        location_map_kb = (location_bytes / 1024) as u64,
        sidecar_kb = sidecar_bytes / 1024,
        "voice pack loaded (memory footprint)"
    );

    // Keep one read handle open for the pack's lifetime. It pins the bytes the
    // sidecar's offsets were computed against, and positioned reads let clip
    // reads share it concurrently without a lock.
    let file =
        File::open(path).map_err(|e| SessionError::Load(format!("{}: {e}", path.display())))?;

    Ok(ZipVoicePack {
        id,
        subtitles,
        locations,
        file: Arc::new(file),
    })
}

/// A voice pack backed by an open handle to its zip, with per-clip byte offsets
/// from the sidecar so audio is read on demand without the `zip` crate. The
/// handle is held behind an `Arc` so a `spawn_blocking` clip read can share it
/// without holding a borrow across the `await`.
pub struct ZipVoicePack {
    id: VoicePackId,
    subtitles: SubtitlesFile,
    locations: ClipTable,
    file: Arc<File>,
}

impl fmt::Debug for ZipVoicePack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZipVoicePack")
            .field("id", &self.id)
            .field("entries", &self.subtitles.entries.len())
            .field("clips", &self.locations.len())
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl LoadedVoicePack for ZipVoicePack {
    fn voice_pack_id(&self) -> VoicePackId {
        self.id
    }

    fn subtitles(&self) -> &SubtitlesFile {
        &self.subtitles
    }

    async fn read_clip(&self, id: &SubtitleId) -> Result<Vec<u8>, SessionError> {
        let Some(location) = self.locations.get(&self.subtitles.entries, id) else {
            return Err(SessionError::MissingClip(id.clone()));
        };
        // Positioned reads share the handle concurrently (no archive lock);
        // DEFLATE clips inflate on the blocking pool, STORE clips are a plain
        // read. The file `Arc` and id are cloned in so the borrow of `self` does
        // not cross the `await`.
        let file = Arc::clone(&self.file);
        let subtitle_id = id.clone();
        tokio::task::spawn_blocking(move || pack_index::read_clip(&file, &location, &subtitle_id))
            .await
            .map_err(|e| SessionError::Audio(format!("voice pack read task failed: {e}")))?
    }
}
