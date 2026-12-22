//! Packed portal buffers to tightly packed RGBA rows.
//!
//! The source may contain any row padding (see [`FrameFormat::stride`]).
//! Formats not negotiated by the stream are rejected by
//! [`FrameFormat::validate`] before this module reads or allocates.

use super::format::{FrameFormat, PixelFormat};

/// Converts one packed buffer to tightly packed RGBA rows.
///
/// The format is validated first, including the converted RGBA byte count, so
/// an expanding layout cannot allocate more than the documented cap.
#[cfg(test)]
pub(crate) fn to_rgba(source: &[u8], format: FrameFormat) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::new();
    to_rgba_into(&mut rgba, source, format)?;
    Ok(rgba)
}

/// Converts one packed buffer into `rgba`, reusing its allocation when the
/// caller already has a correctly sized buffer.
///
/// The stream converts up to 12.5 frames per second at full capture
/// resolution. Allocating a fresh full-frame buffer for every conversion (and
/// then copying it into the published `Arc`) made the frame rate visible as a
/// steady allocator churn in the active-session profile. Reusing the buffer
/// keeps that cost out of the steady state without changing the bytes.
pub(crate) fn to_rgba_into(
    rgba: &mut Vec<u8>,
    source: &[u8],
    format: FrameFormat,
) -> Result<(), String> {
    let format = format.validate()?;
    let required = format.required_bytes()?;
    if source.len() < required {
        return Err(format!(
            "portal stream delivered {} bytes, but {} are required",
            source.len(),
            required
        ));
    }
    let width = usize::try_from(format.width)
        .map_err(|_| "portal stream width does not fit usize".to_owned())?;
    let height = usize::try_from(format.height)
        .map_err(|_| "portal stream height does not fit usize".to_owned())?;
    let out_len = format.rgba_bytes()?;
    if rgba.len() != out_len {
        rgba.resize(out_len, 0);
    }

    let out = rgba.as_mut_slice();
    for row in 0..height {
        let src = &source[row * format.stride..];
        let dst = &mut out[row * width * 4..(row + 1) * width * 4];
        match format.format {
            PixelFormat::Rgba => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 4;
                    chunk.copy_from_slice(&src[offset..offset + 4]);
                }
            }
            PixelFormat::Rgbx => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 4;
                    chunk[0] = src[offset];
                    chunk[1] = src[offset + 1];
                    chunk[2] = src[offset + 2];
                    chunk[3] = 0xff;
                }
            }
            PixelFormat::Bgrx => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 4;
                    chunk[0] = src[offset + 2];
                    chunk[1] = src[offset + 1];
                    chunk[2] = src[offset];
                    chunk[3] = 0xff;
                }
            }
            PixelFormat::Bgra => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 4;
                    chunk[0] = src[offset + 2];
                    chunk[1] = src[offset + 1];
                    chunk[2] = src[offset];
                    chunk[3] = src[offset + 3];
                }
            }
            PixelFormat::Rgb => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 3;
                    chunk[0] = src[offset];
                    chunk[1] = src[offset + 1];
                    chunk[2] = src[offset + 2];
                    chunk[3] = 0xff;
                }
            }
            PixelFormat::Bgr => {
                for (pixel, chunk) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let offset = pixel * 3;
                    chunk[0] = src[offset + 2];
                    chunk[1] = src[offset + 1];
                    chunk[2] = src[offset];
                    chunk[3] = 0xff;
                }
            }
            PixelFormat::Yuy2 => {
                let mut pixel = 0;
                while pixel < width {
                    let pair = pixel / 2;
                    let offset = pair * 4;
                    let y0 = i32::from(src[offset]);
                    let u = i32::from(src[offset + 1]);
                    let y1 = i32::from(src[offset + 2]);
                    let v = i32::from(src[offset + 3]);
                    let (r, g, b) = yuy2_to_rgb(y0, u, v);
                    let dst_offset = pixel * 4;
                    dst[dst_offset] = r;
                    dst[dst_offset + 1] = g;
                    dst[dst_offset + 2] = b;
                    dst[dst_offset + 3] = 0xff;

                    pixel += 1;
                    if pixel < width {
                        let (r, g, b) = yuy2_to_rgb(y1, u, v);
                        let dst_offset = pixel * 4;
                        dst[dst_offset] = r;
                        dst[dst_offset + 1] = g;
                        dst[dst_offset + 2] = b;
                        dst[dst_offset + 3] = 0xff;
                        pixel += 1;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Clamps a fixed-point colour channel to an 8-bit value.
fn clamp_channel(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or(0)
}

/// BT.601 limited-range YUV (the desktop SDR convention) to 8-bit RGB.
fn yuy2_to_rgb(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = (y - 16).max(0) * 298;
    let d = u - 128;
    let e = v - 128;
    let r = (c + 409 * e + 128) >> 8;
    let g = (c - 100 * d - 208 * e + 128) >> 8;
    let b = (c + 516 * d + 128) >> 8;
    (clamp_channel(r), clamp_channel(g), clamp_channel(b))
}

#[cfg(test)]
mod tests {
    use super::super::format::{MAX_DIMENSION, MAX_FRAME_BYTES};
    use super::super::{FrameFormat, PixelFormat};
    use super::{to_rgba, to_rgba_into};

    fn format(format: PixelFormat, width: u32, height: u32, stride: usize) -> FrameFormat {
        FrameFormat {
            width,
            height,
            stride,
            format,
        }
    }

    #[test]
    fn rgba_row_padding_is_skipped() {
        let source = [
            1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 0, // row 0 + padding
            7, 8, 9, 128, 10, 11, 12, 128, 0, 0, 0, 0, // row 1 + padding
        ];
        let rgba = to_rgba(&source, format(PixelFormat::Rgba, 2, 2, 12)).unwrap();
        assert_eq!(
            rgba,
            [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 128, 10, 11, 12, 128]
        );
    }

    #[test]
    fn reusing_a_buffer_keeps_its_allocation_and_converts_the_same_bytes() {
        let source = [30, 20, 10, 0, 60, 50, 40, 0];
        let negotiated = format(PixelFormat::Bgrx, 2, 1, 8);
        let mut rgba = Vec::with_capacity(64);
        rgba.extend_from_slice(&[9; 8]);
        let pointer = rgba.as_ptr();
        to_rgba_into(&mut rgba, &source, negotiated).unwrap();
        assert_eq!(rgba.as_ptr(), pointer);
        assert_eq!(rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn bgrx_is_swizzled_and_forced_opaque() {
        let source = [30, 20, 10, 0, 60, 50, 40, 0];
        let rgba = to_rgba(&source, format(PixelFormat::Bgrx, 2, 1, 8)).unwrap();
        assert_eq!(rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn bgra_preserves_alpha() {
        let source = [30, 20, 10, 7, 60, 50, 40, 200];
        let rgba = to_rgba(&source, format(PixelFormat::Bgra, 2, 1, 8)).unwrap();
        assert_eq!(rgba, [10, 20, 30, 7, 40, 50, 60, 200]);
    }

    #[test]
    fn yuy2_converts_both_pixels_in_a_pair() {
        // Black (Y=16, U=V=128) and white (Y=235, U=V=128).
        let source = [16, 128, 235, 128];
        let rgba = to_rgba(&source, format(PixelFormat::Yuy2, 2, 1, 4)).unwrap();
        assert_eq!(&rgba[0..3], &[0, 0, 0]);
        assert_eq!(rgba[3], 255);
        assert_eq!(&rgba[4..7], &[255, 255, 255]);
        assert_eq!(rgba[7], 255);
    }

    #[test]
    fn odd_width_yuy2_handles_the_last_pixel() {
        let source = [16, 128, 235, 128];
        let rgba = to_rgba(&source, format(PixelFormat::Yuy2, 1, 1, 4)).unwrap();
        assert_eq!(rgba, [0, 0, 0, 255]);
    }

    #[test]
    fn short_buffer_is_rejected_after_format_validation() {
        let source = [0u8; 5];
        assert!(to_rgba(&source, format(PixelFormat::Rgb, 2, 1, 8)).is_err());
    }

    #[test]
    fn expanding_formats_above_the_output_cap_are_rejected_before_reading() {
        // Empty source: the output cap must fail before the delivered-byte
        // check or the RGBA allocation. Input sizes are within the input cap.
        let yuy2 = format(PixelFormat::Yuy2, 16_384, 8_192, 32_768);
        let rgb = format(PixelFormat::Rgb, 16_384, 4_097, 49_152);
        for negotiated in [yuy2, rgb] {
            let error = to_rgba(&[], negotiated).unwrap_err();
            assert!(error.contains("RGBA"), "{error}");
            assert!(error.contains(&MAX_FRAME_BYTES.to_string()), "{error}");
        }
    }

    #[test]
    fn zero_and_absurd_dimensions_are_rejected() {
        let source = [0u8; 16];
        assert!(to_rgba(&source, format(PixelFormat::Rgba, 0, 1, 0)).is_err());
        assert!(to_rgba(&source, format(PixelFormat::Rgba, MAX_DIMENSION + 1, 1, 4)).is_err());
    }
}
