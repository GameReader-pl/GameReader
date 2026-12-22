//! Cover-image handling for the pack-authoring wizard.
//!
//! The wizard lets the author point at an arbitrary image on disk and choose
//! an interactive crop plus an output format (JPEG/PNG). The result is scaled
//! to the canonical pack cover size (460×215, matching Steam grid art) and
//! written into `<pack>/images/cover.{jpg,png}`. Existing cover candidates are
//! removed so the folder ends up with a single canonical cover file.

use std::fs;
use std::path::{Path, PathBuf};

use gr_core::{COVER_CANDIDATES, IMAGES_DIR};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{imageops, DynamicImage, ImageError, ImageReader};

use super::types::{io_err, CoverCrop, CoverFormat, PackAuthoringError};

/// Canonical cover dimensions, matching Steam grid artwork.
const COVER_WIDTH: u32 = 460;
const COVER_HEIGHT: u32 = 215;

/// JPEG quality for the written cover. High enough that re-encode artifacts
/// are invisible at this resolution, without ballooning the pack size.
const COVER_JPEG_QUALITY: u8 = 92;

/// Sets (or clears) the pack's cover image.
///
/// * `source = None` — removes every known cover candidate from the pack
///   folder and returns `Ok(None)`.
/// * `source = Some(path)` — decodes the image, applies the requested crop
///   (or a centre-crop when `crop` is `None`), resizes to 460×215, writes it
///   as `<dir>/images/cover.{jpg,png}` depending on `format`, and returns the
///   relative path.
///
/// All other `images/cover.{jpg,jpeg,png,webp}` candidates are removed first
/// so the pack has exactly one canonical cover file.
pub fn set_pack_cover(
    dir: &Path,
    source: Option<&Path>,
    format: CoverFormat,
    crop: Option<CoverCrop>,
) -> Result<Option<String>, PackAuthoringError> {
    let images_dir = dir.join(IMAGES_DIR);
    if !images_dir.exists() {
        fs::create_dir_all(&images_dir).map_err(|error| io_err(&images_dir, error))?;
    }

    // Remove any existing cover candidate so we don't leave stale covers behind.
    for candidate in COVER_CANDIDATES {
        let path = dir.join(candidate);
        if path.is_file() {
            fs::remove_file(&path).map_err(|error| io_err(&path, error))?;
        }
    }

    let Some(source) = source else {
        return Ok(None);
    };

    let img = ImageReader::open(source)
        .map_err(|error| io_err(source, error))?
        .decode()
        .map_err(|error| image_error(source, error))?;

    // `resize_to_fill` is the "cover" resize: scale to the smallest size that
    // covers the box, then centre-crop the overflow. Unlike `resize` it always
    // yields *exactly* 460×215, which matters because a user crop clamped
    // against a source edge is not necessarily 460:215.
    let cropped = match crop {
        Some(c) => crop_to_rect(&img, &c),
        None => img,
    };
    let resized = cropped.resize_to_fill(COVER_WIDTH, COVER_HEIGHT, imageops::FilterType::Lanczos3);

    let filename = match format {
        CoverFormat::Jpeg => "cover.jpg",
        CoverFormat::Png => "cover.png",
    };
    let dest: PathBuf = images_dir.join(filename);
    let mut out = fs::File::create(&dest).map_err(|error| io_err(&dest, error))?;
    // JPEG has no alpha channel; `write_with_encoder` drops it for us.
    let written = match format {
        CoverFormat::Jpeg => {
            resized.write_with_encoder(JpegEncoder::new_with_quality(&mut out, COVER_JPEG_QUALITY))
        }
        CoverFormat::Png => resized.write_with_encoder(PngEncoder::new(&mut out)),
    };
    written.map_err(|error| image_error(&dest, error))?;

    Ok(Some(format!("{IMAGES_DIR}/{filename}")))
}

/// Extracts the user-selected rectangle, clamped to the source bounds.
fn crop_to_rect(img: &DynamicImage, crop: &CoverCrop) -> DynamicImage {
    let x = crop.x.min(img.width());
    let y = crop.y.min(img.height());
    let w = crop.width.min(img.width() - x).max(1);
    let h = crop.height.min(img.height() - y).max(1);
    DynamicImage::ImageRgba8(imageops::crop_imm(img, x, y, w, h).to_image())
}

fn image_error(path: &Path, source: ImageError) -> PackAuthoringError {
    PackAuthoringError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, source),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn clears_cover_when_source_is_none() {
        let dir = TempDir::new().unwrap();
        let cover = dir.path().join(IMAGES_DIR).join("cover.jpg");
        fs::create_dir_all(cover.parent().unwrap()).unwrap();
        fs::write(&cover, b"fake").unwrap();

        let result = set_pack_cover(dir.path(), None, CoverFormat::Jpeg, None).unwrap();
        assert!(result.is_none());
        assert!(!cover.exists());
    }

    #[test]
    fn writes_resized_cover_from_png() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source.png");
        // 920×430 green PNG.
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            920,
            430,
            image::Rgba([0, 255, 0, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        let result = set_pack_cover(dir.path(), Some(&source), CoverFormat::Jpeg, None).unwrap();
        assert_eq!(result, Some(format!("{IMAGES_DIR}/cover.jpg")));

        let cover = dir.path().join(result.unwrap());
        assert!(cover.exists());
        let written = ImageReader::open(&cover).unwrap().decode().unwrap();
        assert_eq!(written.width(), COVER_WIDTH);
        assert_eq!(written.height(), COVER_HEIGHT);
    }

    #[test]
    fn writes_png_when_requested() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source.png");
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            460,
            215,
            image::Rgba([0, 0, 255, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        let result = set_pack_cover(dir.path(), Some(&source), CoverFormat::Png, None).unwrap();
        assert_eq!(result, Some(format!("{IMAGES_DIR}/cover.png")));
        assert!(dir.path().join(result.unwrap()).exists());
    }

    #[test]
    fn applies_custom_crop() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source.png");
        // 920×430 red PNG.
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            920,
            430,
            image::Rgba([255, 0, 0, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        let crop = CoverCrop {
            x: 0,
            y: 0,
            width: 460,
            height: 215,
        };
        let result =
            set_pack_cover(dir.path(), Some(&source), CoverFormat::Jpeg, Some(crop)).unwrap();
        let cover = dir.path().join(result.unwrap());
        assert!(cover.exists());
        let written = ImageReader::open(&cover).unwrap().decode().unwrap();
        assert_eq!(written.width(), COVER_WIDTH);
        assert_eq!(written.height(), COVER_HEIGHT);
    }

    #[test]
    fn an_off_ratio_crop_still_writes_exactly_460x215() {
        // The cropper clamps its rectangle to the source bounds, so a crop
        // dragged against an edge is not 460:215. An aspect-preserving resize
        // would write e.g. 460×198 here; `resize_to_fill` must not.
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source.png");
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            900,
            900,
            image::Rgba([12, 34, 56, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        // A tall, square-ish crop — nothing like the 460:215 target ratio.
        let crop = CoverCrop {
            x: 100,
            y: 100,
            width: 300,
            height: 700,
        };
        let result = set_pack_cover(dir.path(), Some(&source), CoverFormat::Jpeg, Some(crop))
            .unwrap()
            .unwrap();
        let written = ImageReader::open(dir.path().join(result))
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(
            (written.width(), written.height()),
            (COVER_WIDTH, COVER_HEIGHT)
        );
    }

    #[test]
    fn a_centre_crop_of_a_tall_source_is_exactly_460x215() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source.png");
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            300,
            1200,
            image::Rgba([9, 9, 9, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        let result = set_pack_cover(dir.path(), Some(&source), CoverFormat::Png, None)
            .unwrap()
            .unwrap();
        let written = ImageReader::open(dir.path().join(result))
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(
            (written.width(), written.height()),
            (COVER_WIDTH, COVER_HEIGHT)
        );
    }

    #[test]
    fn replaces_existing_cover_candidates() {
        let dir = TempDir::new().unwrap();
        let images_dir = dir.path().join(IMAGES_DIR);
        fs::create_dir_all(&images_dir).unwrap();
        let old_png = images_dir.join("cover.png");
        let old_webp = images_dir.join("cover.webp");
        fs::write(&old_png, b"fake").unwrap();
        fs::write(&old_webp, b"fake").unwrap();

        let source = dir.path().join("source.png");
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            460,
            215,
            image::Rgba([255, 0, 0, 255]),
        ));
        let mut file = fs::File::create(&source).unwrap();
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();

        set_pack_cover(dir.path(), Some(&source), CoverFormat::Jpeg, None).unwrap();

        assert!(!old_png.exists());
        assert!(!old_webp.exists());
        assert!(images_dir.join("cover.jpg").exists());
    }
}
