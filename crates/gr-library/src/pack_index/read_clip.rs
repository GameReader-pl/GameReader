use std::fs::File;
use std::io::{self, Read};

use gr_core::{SessionError, SubtitleId};

use super::{ClipCompression, ClipLocation};

/// Read one clip's bytes from the pack, decoding per its stored compression.
/// Uses a **positioned** read (no shared cursor), so a single `File` handle can
/// be shared across concurrent reads without a lock and without moving the file
/// position. `id` is only for error text.
pub fn read_clip(
    file: &File,
    location: &ClipLocation,
    id: &SubtitleId,
) -> Result<Vec<u8>, SessionError> {
    let len = usize::try_from(location.compressed_size)
        .map_err(|_| SessionError::Audio(format!("clip {}: size too large", id.as_str())))?;
    let mut raw = vec![0u8; len];
    read_exact_at(file, &mut raw, location.data_start)
        .map_err(|e| SessionError::Audio(format!("clip {}: read failed: {e}", id.as_str())))?;

    match location.compression {
        ClipCompression::Stored => Ok(raw),
        ClipCompression::Deflate => {
            let mut out = Vec::with_capacity(len);
            flate2::read::DeflateDecoder::new(raw.as_slice())
                .read_to_end(&mut out)
                .map_err(|e| {
                    SessionError::Audio(format!("clip {}: inflate failed: {e}", id.as_str()))
                })?;
            Ok(out)
        }
        ClipCompression::Unsupported => Err(SessionError::Audio(format!(
            "clip {}: unsupported zip compression method",
            id.as_str()
        ))),
    }
}

/// Fill `buf` from `file` starting at absolute `offset`, using the platform's
/// positioned-read primitive so concurrent reads through a shared handle never
/// disturb each other's file position.
#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut filled = 0;
    while filled < buf.len() {
        let n = file.seek_read(&mut buf[filled..], offset + filled as u64)?;
        if n == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        filled += n;
    }
    Ok(())
}
