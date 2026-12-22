//! Filesystem helpers shared by the authoring and validation passes.

use std::fs::{self, File};
use std::path::Path;

/// Opens `path` for read, hinting a front-to-back access pattern.
///
/// On Windows, the file is opened with `FILE_FLAG_SEQUENTIAL_SCAN` so the
/// OS cache manager and Windows Defender's real-time scanner can coalesce
/// their work instead of treating each read as a random-access event. The
/// flag is a no-op on other platforms.
///
/// Used by every pass that walks a whole file front-to-back: the header
/// sniff (a tiny leading read), the deep decode pass, and the authoring
/// pipeline's source-file decode. All three run over the same
/// tens-of-thousands-of-files corpora, where the per-open scanner overhead
/// is what dominates rather than the reads themselves.
pub(crate) fn open_sequential(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_SEQUENTIAL_SCAN — a hint to the cache manager and to
        // AV real-time scanners that this file is read front-to-back. The
        // scanner is allowed to coalesce its work; without the flag
        // Defender treats every tiny read as an independent event.
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        fs::File::open(path)
    }
}
