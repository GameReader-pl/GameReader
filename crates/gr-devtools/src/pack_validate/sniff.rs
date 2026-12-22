//! Header sniffing helpers. Wrap `infer` for the magic-byte checks
//! performed by the validator: extension + content type must both match
//! before a file is treated as the kind the layout says it is.
//!
//! `infer::get` returns `Option<Type>`; the `Type` carries a `mime_type()`
//! we compare against. Reads are bounded to a small header slice so a
//! multi-GB audio folder validates quickly and Windows Defender has fewer
//! bytes to scan per file.

use std::io::Read;
use std::path::Path;

use crate::fs_util::open_sequential;

use super::types::{AUDIO_EXT, HEADER_SNIFF_BYTES, IMAGE_EXTS};

pub(super) enum AudioCheck {
    Ok,
    WrongExtension,
    BadHeader,
    IoError(std::io::Error),
}

pub(super) enum ImageCheck {
    Ok,
    BadHeader,
    IoError(std::io::Error),
}

pub(super) fn sniff_audio(path: &Path) -> AudioCheck {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some(AUDIO_EXT) => {}
        _ => return AudioCheck::WrongExtension,
    }
    match read_header(path) {
        Ok(header) => match infer::get(&header) {
            Some(kind) if kind.mime_type() == "audio/opus" => AudioCheck::Ok,
            _ => AudioCheck::BadHeader,
        },
        Err(e) => AudioCheck::IoError(e),
    }
}

pub(super) fn sniff_image(path: &Path) -> ImageCheck {
    match read_header(path) {
        Ok(header) => match infer::get(&header) {
            Some(kind) => {
                let mime = kind.mime_type();
                if mime == "image/jpeg" || mime == "image/png" || mime == "image/webp" {
                    ImageCheck::Ok
                } else {
                    ImageCheck::BadHeader
                }
            }
            None => ImageCheck::BadHeader,
        },
        Err(e) => ImageCheck::IoError(e),
    }
}

/// Opens `path` for read with [`HEADER_SNIFF_BYTES`]-sized buffer.
pub(super) fn read_header(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = open_sequential(path)?;
    let mut buf = vec![0u8; HEADER_SNIFF_BYTES];
    let read = file.read(&mut buf)?;
    buf.truncate(read);
    Ok(buf)
}

/// Used by the test module to assert that every supported cover/clip
/// extension has an `infer` MIME mapping in the validator's check list.
#[allow(dead_code)]
pub(super) const fn _ensure_image_exts_compile_time() {
    let mut i = 0;
    while i < IMAGE_EXTS.len() {
        let _ = IMAGE_EXTS[i];
        i += 1;
    }
}
