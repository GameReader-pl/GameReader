//! Reusable PNG + base64 encoder with thread-local buffers. Avoids per-tick
//! `Vec::with_capacity(8 MiB)` + base64 string reallocation in continuous
//! mode.
//!
//! The `RefCell` borrow is `!Send` — safe because every preview command runs
//! its blocking body inside `tokio::task::spawn_blocking` on a single thread.

use std::cell::RefCell;
use std::io::Cursor;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use image::{DynamicImage, ImageEncoder, RgbaImage};

use crate::commands::dev_preview::types::DevError;

thread_local! {
    static PNG_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(2 * 1024 * 1024));
    static B64_BUF: RefCell<String> = RefCell::new(String::with_capacity(3 * 1024 * 1024));
}

/// Encode `img` as PNG bytes. Clears the thread-local buffer first so the
/// capacity is reused across calls.
pub fn encode_png_bytes(img: &DynamicImage) -> Result<Vec<u8>, DevError> {
    let rgba: RgbaImage = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    PNG_BUF.with(|buf| {
        let mut buf = buf.borrow_mut();
        buf.clear();
        let encoder = image::codecs::png::PngEncoder::new(Cursor::new(&mut *buf));
        encoder
            .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .map_err(|e| DevError::CaptureFailed(format!("png encode: {e}")))?;
        // Copy out of the mutable buffer into a fresh Vec owned by the caller.
        Ok(buf.clone())
    })
}

/// Encode `img` as a base64 PNG string.
pub fn encode_base64_png(img: &DynamicImage) -> Result<String, DevError> {
    let bytes = encode_png_bytes(img)?;
    Ok(BASE64.encode(bytes))
}

/// Encode an existing `RgbaImage` as a base64 PNG string.
pub fn encode_base64_png_rgba(rgba: &RgbaImage, w: u32, h: u32) -> Result<String, DevError> {
    PNG_BUF.with(|png| {
        let mut png = png.borrow_mut();
        png.clear();
        let encoder = image::codecs::png::PngEncoder::new(Cursor::new(&mut *png));
        encoder
            .write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .map_err(|e| DevError::CaptureFailed(format!("png encode: {e}")))?;
        let png_bytes = png.clone();
        drop(png);
        B64_BUF.with(|b64| {
            let mut b64 = b64.borrow_mut();
            b64.clear();
            base64::engine::general_purpose::STANDARD.encode_string(&png_bytes, &mut b64);
            Ok(b64.clone())
        })
    })
}

/// Encode `bytes` as base64 into a fresh String (reusing the thread-local
/// buffer for the encoder output).
#[allow(dead_code)]
pub fn encode_base64(bytes: &[u8]) -> String {
    B64_BUF.with(|b64| {
        let mut b64 = b64.borrow_mut();
        b64.clear();
        BASE64.encode_string(bytes, &mut b64);
        b64.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_rgba(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([(x * 10) as u8, (y * 10) as u8, 255, 255])
        })
    }

    #[test]
    fn encode_png_bytes_round_trips_dimensions_and_pixels() {
        let rgba = tiny_rgba(4, 3);
        let img = DynamicImage::ImageRgba8(rgba.clone());
        let bytes = encode_png_bytes(&img).expect("encode succeeds");
        // PNG magic number.
        assert_eq!(
            &bytes[0..8],
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
        );
        let decoded = image::load_from_memory(&bytes).expect("decode succeeds");
        assert_eq!(decoded.to_rgba8(), rgba);
    }

    #[test]
    fn encode_png_bytes_reuses_the_thread_local_buffer_across_calls() {
        // Encoding a large image then a small one must not leave stale bytes
        // from the previous (bigger) buffer trailing in the output — `clear()`
        // has to actually happen before every call.
        let big = DynamicImage::ImageRgba8(tiny_rgba(20, 20));
        let small = DynamicImage::ImageRgba8(tiny_rgba(2, 2));
        let _ = encode_png_bytes(&big).unwrap();
        let bytes = encode_png_bytes(&small).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
    }

    #[test]
    fn encode_base64_png_produces_valid_base64_of_a_valid_png() {
        let img = DynamicImage::ImageRgba8(tiny_rgba(3, 2));
        let b64 = encode_base64_png(&img).expect("encode succeeds");
        let bytes = BASE64.decode(&b64).expect("valid base64");
        let decoded = image::load_from_memory(&bytes).expect("valid png");
        assert_eq!((decoded.width(), decoded.height()), (3, 2));
    }

    #[test]
    fn encode_base64_png_rgba_matches_encode_base64_png() {
        let rgba = tiny_rgba(5, 4);
        let via_rgba = encode_base64_png_rgba(&rgba, 5, 4).unwrap();
        let via_dynamic = encode_base64_png(&DynamicImage::ImageRgba8(rgba)).unwrap();
        assert_eq!(via_rgba, via_dynamic);
    }

    #[test]
    #[should_panic(expected = "Invalid buffer length")]
    fn encode_base64_png_rgba_trusts_the_caller_supplied_dimensions() {
        // `encode_base64_png_rgba` takes (w, h) separately from the raw
        // buffer (unlike `encode_png_bytes`, which derives them from the
        // image itself) precisely so a caller composing a canvas can pass
        // the canvas's own size — see `compose_overlay`. Every call site
        // passes a buffer that actually matches, but a mismatch is a caller
        // bug: the underlying PNG encoder asserts on it rather than
        // returning a `Result`, so this pins that (unfortunate but
        // pre-existing) behaviour instead of silently documenting a
        // graceful error path that doesn't exist.
        let rgba = tiny_rgba(2, 2);
        let _ = encode_base64_png_rgba(&rgba, 3, 3);
    }

    #[test]
    fn encode_base64_round_trips_arbitrary_bytes() {
        let bytes = [0u8, 1, 2, 255, 254, 128];
        let encoded = encode_base64(&bytes);
        assert_eq!(BASE64.decode(&encoded).unwrap(), bytes);
    }

    #[test]
    fn encode_base64_reuses_the_thread_local_buffer_across_calls() {
        let first = encode_base64(&[1, 2, 3, 4, 5]);
        let second = encode_base64(&[9, 9]);
        assert_eq!(second, BASE64.encode([9, 9]));
        assert_ne!(first, second);
    }
}
