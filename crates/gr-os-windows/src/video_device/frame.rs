//! Device frames in a tightly packed copy of the driver's pixel layout, and
//! the conversion of a sub-rectangle of one to RGBA.
//!
//! Frames stay in their native layout until a capture asks for them: a capture
//! card delivers 30–60 frames a second while OCR reads a few, so converting
//! every frame would spend CPU on pixels nobody looks at.

mod yuv;

use gr_core::PixelRect;
use image::RgbaImage;

use crate::bgra;

/// Pixel layouts read without a decoder in the pipeline. Anything else
/// (typically MJPG) is converted to [`PixelFormat::Bgrx`] by Media Foundation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PixelFormat {
    /// 8-bit luma plane followed by an interleaved half-height UV plane.
    Nv12,
    /// Packed 4:2:2 — `Y0 U Y1 V` per pixel pair.
    Yuy2,
    /// 32-bit `B G R X`.
    Bgrx,
}

/// YUV → RGB coefficients. Both are limited ("studio") range, which is what
/// capture devices emit for video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum YuvMatrix {
    Bt601,
    Bt709,
}

impl YuvMatrix {
    /// HD video is BT.709 and SD is BT.601 unless the driver says otherwise.
    pub(crate) fn for_height(height: u32) -> Self {
        if height >= 720 {
            Self::Bt709
        } else {
            Self::Bt601
        }
    }

    /// `(red_v, green_u, green_v, blue_u)` in 8.8 fixed point.
    fn coefficients(self) -> (i32, i32, i32, i32) {
        match self {
            Self::Bt601 => (409, -100, -208, 516),
            Self::Bt709 => (459, -55, -136, 541),
        }
    }
}

impl PixelFormat {
    /// `(rows, bytes per row)` of the packed copy for a `width`x`height` frame.
    /// NV12 counts the chroma rows after the luma rows.
    pub(crate) fn packed_layout(self, width: u32, height: u32) -> (usize, usize) {
        let width = width as usize;
        let height = height as usize;
        let even_width = width.div_ceil(2) * 2;
        match self {
            Self::Nv12 => (height + height.div_ceil(2), even_width),
            Self::Yuy2 => (height, even_width * 2),
            Self::Bgrx => (height, width * 4),
        }
    }
}

/// One frame copied out of the device buffer.
#[derive(Debug, Clone)]
pub(crate) struct RawFrame {
    pub format: PixelFormat,
    pub matrix: YuvMatrix,
    pub width: u32,
    pub height: u32,
    /// Packed rows as described by [`PixelFormat::packed_layout`].
    pub data: Vec<u8>,
}

impl RawFrame {
    /// The whole frame as RGBA.
    pub(crate) fn to_rgba(&self) -> RgbaImage {
        self.region_to_rgba(PixelRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        })
    }

    /// `rect` (clamped to the frame) as RGBA. A rect entirely outside the
    /// frame yields a 1x1 black image rather than an error, matching how the
    /// screen tiers clamp ROIs to the target surface.
    pub(crate) fn region_to_rgba(&self, rect: PixelRect) -> RgbaImage {
        let x0 = rect.x.clamp(0, self.width as i32) as u32;
        let y0 = rect.y.clamp(0, self.height as i32) as u32;
        let x1 = (i64::from(rect.x) + i64::from(rect.width)).clamp(0, i64::from(self.width)) as u32;
        let y1 =
            (i64::from(rect.y) + i64::from(rect.height)).clamp(0, i64::from(self.height)) as u32;
        if x1 <= x0 || y1 <= y0 {
            return RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]));
        }
        let (_, pitch) = self.format.packed_layout(self.width, self.height);
        let mut out = RgbaImage::new(x1 - x0, y1 - y0);
        let rows = out.as_mut().chunks_exact_mut((x1 - x0) as usize * 4);
        let (left, right) = (x0 as usize, x1 as usize);
        // Chroma is aligned to the original frame, even when the crop starts
        // or ends halfway through a pair. Packed rows include the last pair.
        let start = left & !1;
        let end = right.next_multiple_of(2);
        for (y, dst) in (y0 as usize..y1 as usize).zip(rows) {
            let row = &self.data[y * pitch..][..pitch];
            match self.format {
                PixelFormat::Bgrx => bgra::write_rgba_row(&row[left * 4..right * 4], dst, true),
                PixelFormat::Yuy2 => {
                    let pairs = row[start * 2..end * 2].as_chunks::<4>().0;
                    yuv::write_row(self.matrix, left, pairs.iter().copied(), dst);
                }
                PixelFormat::Nv12 => {
                    let uv = (self.height as usize + y / 2) * pitch;
                    let chroma = self.data[uv + start..uv + end].as_chunks::<2>().0;
                    let luma = row[start..end].as_chunks::<2>().0;
                    let pairs = luma
                        .iter()
                        .zip(chroma)
                        .map(|(&[a, b], &[u, v])| [a, u, b, v]);
                    yuv::write_row(self.matrix, left, pairs, dst);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
