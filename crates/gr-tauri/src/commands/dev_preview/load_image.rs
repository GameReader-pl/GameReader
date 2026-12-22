//! Read an image file from disk and return it as a base64 PNG string.
//! Supports any format the `image` crate was built with (PNG, JPEG by
//! default).

use crate::commands::dev_preview::encoding::encode_base64_png;
use crate::commands::dev_preview::types::DevError;

#[allow(dead_code)]
pub fn load_image_as_base64_png(path: String) -> Result<String, DevError> {
    let bytes =
        std::fs::read(&path).map_err(|e| DevError::CaptureFailed(format!("read failed: {e}")))?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| DevError::CaptureFailed(format!("decode failed: {e}")))?;
    encode_base64_png(&img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

    fn write_png(dir: &std::path::Path, name: &str, w: u32, h: u32) -> String {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let path = dir.join(name);
        img.save(&path).expect("write fixture png");
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn loads_a_png_and_returns_base64_of_the_same_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_png(dir.path(), "fixture.png", 6, 5);
        let b64 = load_image_as_base64_png(path).expect("loads successfully");
        let bytes = BASE64.decode(&b64).expect("valid base64");
        let decoded = image::load_from_memory(&bytes).expect("valid png");
        assert_eq!((decoded.width(), decoded.height()), (6, 5));
    }

    #[test]
    fn loads_a_jpeg_and_re_encodes_as_png() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.jpg");
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        image::DynamicImage::ImageRgba8(img)
            .to_rgb8()
            .save_with_format(&path, image::ImageFormat::Jpeg)
            .expect("write jpeg fixture");
        let b64 = load_image_as_base64_png(path.to_string_lossy().into_owned())
            .expect("loads and re-encodes");
        let bytes = BASE64.decode(&b64).expect("valid base64");
        let decoded = image::load_from_memory(&bytes).expect("valid png");
        assert_eq!((decoded.width(), decoded.height()), (4, 4));
    }

    #[test]
    fn missing_file_surfaces_a_read_failed_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist.png");
        let err = load_image_as_base64_png(missing.to_string_lossy().into_owned()).unwrap_err();
        match err {
            DevError::CaptureFailed(msg) => assert!(msg.starts_with("read failed:")),
            other => panic!("expected CaptureFailed, got {other:?}"),
        }
    }

    #[test]
    fn corrupt_file_surfaces_a_decode_failed_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt.png");
        std::fs::write(&path, b"not a real image").unwrap();
        let err = load_image_as_base64_png(path.to_string_lossy().into_owned()).unwrap_err();
        match err {
            DevError::CaptureFailed(msg) => assert!(msg.starts_with("decode failed:")),
            other => panic!("expected CaptureFailed, got {other:?}"),
        }
    }
}
