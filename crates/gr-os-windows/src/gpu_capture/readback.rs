#![allow(unsafe_code)]

use std::collections::HashMap;
use std::fmt;
use std::slice;

use gr_core::PixelRect;
use image::RgbaImage;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Resource, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
};

use super::d3d::D3dDevice;
use super::tonemap::{self, HdrToSdrLut};
use crate::bgra;

const STAGING_CACHE_CAPACITY: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadbackError {
    SourceTooSmall { needed: usize, actual: usize },
    ZeroExtent,
    PitchTooSmall { row_pitch: usize, width: u32 },
    InvalidRect(String),
    UnsupportedFormat(i32),
    Windows(String),
    ImageAllocation,
}

impl fmt::Display for ReadbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTooSmall { needed, actual } => {
                write!(
                    f,
                    "source buffer too small: needed {needed} bytes, got {actual}"
                )
            }
            Self::ZeroExtent => write!(f, "width and height must be greater than zero"),
            Self::PitchTooSmall { row_pitch, width } => {
                write!(f, "row pitch {row_pitch} is smaller than width {width} * 4")
            }
            Self::InvalidRect(message) => f.write_str(message),
            Self::UnsupportedFormat(format) => {
                write!(f, "unsupported capture texture format {format}")
            }
            Self::Windows(message) => f.write_str(message),
            Self::ImageAllocation => write!(f, "failed to construct RGBA image"),
        }
    }
}

impl std::error::Error for ReadbackError {}

pub(crate) fn bgra_to_rgba_image(
    src: &[u8],
    row_pitch: usize,
    width: u32,
    height: u32,
) -> Result<RgbaImage, ReadbackError> {
    bgra_to_rgba_inner(src, row_pitch, width, height, false)
}

/// Like [`bgra_to_rgba_image`], but forces the alpha channel to `0xFF` while
/// the BGRA bytes are still hot in cache. Use this when the source pixels come
/// from a GDI DIB section (`CreateDIBSection` always returns alpha-zero
/// BGRA pixels) — avoids the otherwise mandatory second pass over the buffer.
pub(crate) fn bgra_to_rgba_opaque_image(
    src: &[u8],
    row_pitch: usize,
    width: u32,
    height: u32,
) -> Result<RgbaImage, ReadbackError> {
    bgra_to_rgba_inner(src, row_pitch, width, height, true)
}

fn bgra_to_rgba_inner(
    src: &[u8],
    row_pitch: usize,
    width: u32,
    height: u32,
    force_opaque: bool,
) -> Result<RgbaImage, ReadbackError> {
    if width == 0 || height == 0 {
        return Err(ReadbackError::ZeroExtent);
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let tight_pitch = width_usize
        .checked_mul(4)
        .ok_or(ReadbackError::ImageAllocation)?;
    if row_pitch < tight_pitch {
        return Err(ReadbackError::PitchTooSmall { row_pitch, width });
    }
    let needed = row_pitch
        .checked_mul(height_usize)
        .ok_or(ReadbackError::ImageAllocation)?;
    if src.len() < needed {
        return Err(ReadbackError::SourceTooSmall {
            needed,
            actual: src.len(),
        });
    }
    // The checked source extent also bounds the tightly packed destination.
    let mut image = RgbaImage::new(width, height);
    let input = src[..needed].chunks_exact(row_pitch);
    let output = image.as_mut().chunks_exact_mut(tight_pitch);
    for (row, dst) in input.zip(output) {
        bgra::write_rgba_row(&row[..tight_pitch], dst, force_opaque);
    }
    Ok(image)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StagingCacheKey {
    width: u32,
    height: u32,
    format: i32,
}

#[derive(Debug)]
struct StagingEntry {
    texture: ID3D11Texture2D,
    last_used: u64,
}

#[derive(Debug, Default)]
pub(crate) struct StagingCache {
    entries: HashMap<StagingCacheKey, StagingEntry>,
    clock: u64,
    /// HDR → SDR mapping for `R16G16B16A16_FLOAT` sources; set by sessions
    /// that capture an HDR display. See [`super::tonemap`].
    tonemap: Option<HdrToSdrLut>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PixelKind {
    Bgra8,
    Rgba16F,
}

impl StagingCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn tonemap(&self) -> Option<&HdrToSdrLut> {
        self.tonemap.as_ref()
    }

    pub(crate) fn set_tonemap(&mut self, tonemap: Option<HdrToSdrLut>) {
        self.tonemap = tonemap;
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn read_rois(
        &mut self,
        d3d: &D3dDevice,
        source: &ID3D11Texture2D,
        rois: &[PixelRect],
    ) -> Result<Vec<RgbaImage>, ReadbackError> {
        let source_desc = texture_desc(source);
        let pixel_kind = pixel_kind(source_desc.Format)?;
        if pixel_kind == PixelKind::Rgba16F && self.tonemap.is_none() {
            return Err(ReadbackError::Windows(
                "FP16 capture frame arrived without an HDR tone map".to_owned(),
            ));
        }
        let source_resource: ID3D11Resource = source
            .cast()
            .map_err(|error| ReadbackError::Windows(error.to_string()))?;
        let mut images = Vec::with_capacity(rois.len());

        // The D3D immediate-context mutex is taken per ROI rather than once
        // for the entire batch so that two concurrent workers (e.g. the
        // picker's two worker threads, both landing on the WGC tier) interleave
        // their GPU work instead of serializing the entire ROI batch on a
        // single lock. The CPU-side BGRA→RGBA conversion still runs while the
        // lock is held because the mapped pointer is only valid until `Unmap`.
        for roi in rois {
            validate_rect(*roi, source_desc.Width, source_desc.Height)?;
            let staging = self.staging_texture(d3d, *roi, source_desc.Format)?;
            let staging_resource: ID3D11Resource = staging
                .cast()
                .map_err(|error| ReadbackError::Windows(error.to_string()))?;
            let source_box = D3D11_BOX {
                left: roi.x as u32,
                top: roi.y as u32,
                front: 0,
                right: roi.x as u32 + roi.width,
                bottom: roi.y as u32 + roi.height,
                back: 1,
            };
            let context = d3d.context();
            // SAFETY: both resources are live on the same device and `source_box` was bounds-checked.
            unsafe {
                context.CopySubresourceRegion(
                    &staging_resource,
                    0,
                    0,
                    0,
                    0,
                    &source_resource,
                    0,
                    Some(&source_box),
                );
            }
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: the destination is a staging resource with CPU read access and `mapped` is writable.
            unsafe {
                context
                    .Map(&staging_resource, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|error| ReadbackError::Windows(error.to_string()))?;
            }
            let byte_len = (mapped.RowPitch as usize)
                .checked_mul(roi.height as usize)
                .ok_or(ReadbackError::ImageAllocation);
            let converted = byte_len.and_then(|byte_len| {
                if mapped.pData.is_null() {
                    return Err(ReadbackError::Windows(
                        "D3D11 Map returned a null data pointer".to_owned(),
                    ));
                }
                // SAFETY: Map exposes at least RowPitch * height bytes until the matching Unmap.
                let bytes = unsafe { slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len) };
                let pitch = mapped.RowPitch as usize;
                match (pixel_kind, &self.tonemap) {
                    (PixelKind::Rgba16F, Some(lut)) => {
                        tonemap::rgba16f_to_rgba_image(bytes, pitch, roi.width, roi.height, lut)
                    }
                    _ => bgra_to_rgba_image(bytes, pitch, roi.width, roi.height),
                }
            });
            // SAFETY: this exactly matches the successful Map above.
            unsafe { context.Unmap(&staging_resource, 0) };
            images.push(converted?);
        }
        Ok(images)
    }

    pub(crate) fn read_full(
        &mut self,
        d3d: &D3dDevice,
        source: &ID3D11Texture2D,
    ) -> Result<RgbaImage, ReadbackError> {
        let desc = texture_desc(source);
        let rect = PixelRect {
            x: 0,
            y: 0,
            width: desc.Width,
            height: desc.Height,
        };
        self.read_rois(d3d, source, &[rect])?
            .pop()
            .ok_or(ReadbackError::ImageAllocation)
    }

    fn staging_texture(
        &mut self,
        d3d: &D3dDevice,
        roi: PixelRect,
        format: DXGI_FORMAT,
    ) -> Result<ID3D11Texture2D, ReadbackError> {
        self.clock = self.clock.wrapping_add(1);
        let key = StagingCacheKey {
            width: roi.width,
            height: roi.height,
            format: format.0,
        };
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = self.clock;
            return Ok(entry.texture.clone());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: roi.width,
            Height: roi.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut texture = None;
        // SAFETY: `desc` describes a valid CPU-readable staging texture and output storage is valid.
        unsafe {
            d3d.device()
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .map_err(|error| ReadbackError::Windows(error.to_string()))?;
        }
        let texture = texture.ok_or_else(|| {
            ReadbackError::Windows("CreateTexture2D returned no texture".to_owned())
        })?;
        if self.entries.len() >= STAGING_CACHE_CAPACITY {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key)
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(
            key,
            StagingEntry {
                texture: texture.clone(),
                last_used: self.clock,
            },
        );
        Ok(texture)
    }
}

fn texture_desc(texture: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is valid writable storage for this live texture.
    unsafe { texture.GetDesc(&mut desc) };
    desc
}

fn pixel_kind(format: DXGI_FORMAT) -> Result<PixelKind, ReadbackError> {
    if format == DXGI_FORMAT_B8G8R8A8_UNORM || format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB {
        Ok(PixelKind::Bgra8)
    } else if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
        Ok(PixelKind::Rgba16F)
    } else {
        Err(ReadbackError::UnsupportedFormat(format.0))
    }
}

fn validate_rect(rect: PixelRect, width: u32, height: u32) -> Result<(), ReadbackError> {
    if rect.width == 0 || rect.height == 0 {
        return Err(ReadbackError::ZeroExtent);
    }
    if rect.x < 0 || rect.y < 0 {
        return Err(ReadbackError::InvalidRect(format!(
            "capture ROI has a negative origin ({}, {})",
            rect.x, rect.y
        )));
    }
    let right = (rect.x as u32).checked_add(rect.width);
    let bottom = (rect.y as u32).checked_add(rect.height);
    if right.is_none_or(|right| right > width) || bottom.is_none_or(|bottom| bottom > height) {
        return Err(ReadbackError::InvalidRect(format!(
            "capture ROI ({}, {}, {}, {}) exceeds texture {}x{}",
            rect.x, rect.y, rect.width, rect.height, width, height
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bgra_and_preserves_alpha() {
        let image = bgra_to_rgba_image(&[0x10, 0x20, 0x30, 0x44], 4, 1, 1).unwrap();
        assert_eq!(image.as_raw(), &[0x30, 0x20, 0x10, 0x44]);
    }

    #[test]
    fn opaque_helper_forces_alpha_to_max() {
        let image = bgra_to_rgba_opaque_image(&[0x10, 0x20, 0x30, 0x00], 4, 1, 1).unwrap();
        assert_eq!(image.as_raw(), &[0x30, 0x20, 0x10, 0xFF]);
    }

    #[test]
    fn respects_pitch_padding_and_odd_width() {
        let source = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 0, 0, 0, 0];
        let image = bgra_to_rgba_image(&source, 16, 3, 1).unwrap();
        assert_eq!(image.as_raw(), &[3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12]);
    }

    #[test]
    fn padded_rows_preserve_or_replace_alpha_without_copying_padding() {
        let (width, height) = (37, 3);
        for padding in [0, 1, 12, 108] {
            let pitch = width as usize * 4 + padding;
            let len = pitch * height as usize;
            let source: Vec<_> = (0..len + 4).map(|i| (i * 73) as u8).collect();
            let expected = RgbaImage::from_fn(width, height, |x, y| {
                let i = y as usize * pitch + x as usize * 4;
                image::Rgba([source[i + 2], source[i + 1], source[i], source[i + 3]])
            });
            let opaque = RgbaImage::from_fn(width, height, |x, y| {
                let [r, g, b, _] = expected.get_pixel(x, y).0;
                image::Rgba([r, g, b, 255])
            });
            assert_eq!(
                bgra_to_rgba_image(&source, pitch, width, height).unwrap(),
                expected
            );
            assert_eq!(
                bgra_to_rgba_opaque_image(&source, pitch, width, height).unwrap(),
                opaque
            );
        }
    }

    #[test]
    fn rejects_truncated_last_row() {
        let error = bgra_to_rgba_image(&[0; 19], 12, 2, 2).unwrap_err();
        assert_eq!(
            error,
            ReadbackError::SourceTooSmall {
                needed: 24,
                actual: 19
            }
        );
    }

    #[test]
    fn rejects_short_pitch() {
        let error = bgra_to_rgba_image(&[0; 8], 7, 2, 1).unwrap_err();
        assert_eq!(
            error,
            ReadbackError::PitchTooSmall {
                row_pitch: 7,
                width: 2
            }
        );
    }

    #[test]
    fn classifies_capture_formats() {
        assert_eq!(pixel_kind(DXGI_FORMAT_B8G8R8A8_UNORM), Ok(PixelKind::Bgra8));
        assert_eq!(
            pixel_kind(DXGI_FORMAT_R16G16B16A16_FLOAT),
            Ok(PixelKind::Rgba16F)
        );
        assert!(pixel_kind(DXGI_FORMAT(0)).is_err());
    }

    #[test]
    fn validates_roi_bounds() {
        assert!(validate_rect(
            PixelRect {
                x: 9,
                y: 0,
                width: 2,
                height: 1
            },
            10,
            10
        )
        .is_err());
        assert!(validate_rect(
            PixelRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10
            },
            10,
            10
        )
        .is_ok());
    }
}
