//! Per-file streaming helpers. Each pack entry is copied from its source
//! `File` into the open zip in fixed-size chunks — never buffered whole —
//! so multi-GB audio stays at a constant peak memory footprint.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::SystemTime;

use time::OffsetDateTime;
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipWriter};

use super::types::{io_err, PackBuildError};

/// Buffer size used to stream each file through the zip writer. 1 MiB
/// matches the import-path pattern (`crate::import::stream_copy_and_hash`)
/// — peak memory stays constant for multi-GB audio.
const COPY_BUF: usize = 1 << 20;

/// Owns the single staging buffer every pack entry is streamed through.
///
/// One buffer per **build**, not per file. A 150k-clip pack writes 150k
/// entries of a few kilobytes each; allocating (and zero-filling) a fresh
/// 1 MiB `Vec` for each one meant ~150 GB of pure `memset` before a single
/// useful byte moved, which is CPU spent on nothing at all. Reading
/// directly into the buffer also removes the second 1 MiB `BufReader`
/// allocation that used to sit in front of it: the reads are already
/// buffer-sized, so the extra layer only copied the same bytes twice.
pub(super) struct Copier {
    buf: Vec<u8>,
}

impl Copier {
    pub(super) fn new() -> Self {
        Self {
            buf: vec![0u8; COPY_BUF],
        }
    }

    /// Streams `source` into `writer` under `archive_name` with `opts`.
    /// Peak memory is bounded by [`COPY_BUF`] regardless of the source file
    /// size. Returns the number of source bytes written, so the caller can
    /// advance its progress total without a separate `metadata()` call.
    pub(super) fn stream_file_into_zip(
        &mut self,
        writer: &mut ZipWriter<File>,
        source: &Path,
        archive_name: &str,
        opts: SimpleFileOptions,
        out_path: &Path,
    ) -> Result<u64, PackBuildError> {
        writer
            .start_file(archive_name, opts)
            .map_err(|e| PackBuildError::Zip(e.to_string()))?;
        let mut reader = File::open(source).map_err(|e| io_err(source, e))?;
        let mut written = 0u64;
        loop {
            let read = reader.read(&mut self.buf).map_err(|e| io_err(source, e))?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&self.buf[..read])
                .map_err(|e| io_err(out_path, e))?;
            written += read as u64;
        }
        Ok(written)
    }
}

/// Returns `opts` stamped with `modified`, so zip entries carry the real
/// file date instead of the zip crate's 1980-01-01 fallback. Falls back to
/// `opts` unchanged when the mtime is unavailable or out of the zip
/// DateTime's representable range (1980-2107).
pub(super) fn with_mtime(
    opts: SimpleFileOptions,
    modified: Option<SystemTime>,
) -> SimpleFileOptions {
    let Some(modified) = modified else {
        return opts;
    };
    let offset_dt = OffsetDateTime::from(modified);
    let Ok(dt) = DateTime::try_from(time::PrimitiveDateTime::new(
        offset_dt.date(),
        offset_dt.time(),
    )) else {
        return opts;
    };
    opts.last_modified_time(dt)
}

/// [`with_mtime`] for the handful of single-file pack entries, which are
/// not enumerated through [`super::walk::list_files_sorted`] and so have to
/// read their own mtime. Never called per-clip.
pub(super) fn with_source_mtime(opts: SimpleFileOptions, source: &Path) -> SimpleFileOptions {
    with_mtime(opts, source.metadata().and_then(|m| m.modified()).ok())
}
