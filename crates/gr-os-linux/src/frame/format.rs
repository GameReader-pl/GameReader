//! Untrusted portal frame geometry, pixel layouts and size bounds.
//!
//! A compositor chooses the dimensions, stride and packed layout. Both the
//! source buffer and the tightly packed RGBA copy are bounded here, before the
//! stream reads pixels or the converter allocates its output.

/// Largest frame dimension accepted from a portal stream. A malicious or
/// broken compositor must not make the app allocate an arbitrary buffer.
pub(crate) const MAX_DIMENSION: u32 = 16_384;

/// Largest frame accepted in either direction of the conversion: one source
/// buffer or one converted RGBA frame.
pub(crate) const MAX_FRAME_BYTES: usize = 256 * 1024 * 1024;

/// Packed pixel layouts the portal adapter understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PixelFormat {
    /// `R G B A`, 4 bytes per pixel.
    Rgba,
    /// `R G B X`, 4 bytes per pixel; alpha is forced opaque.
    Rgbx,
    /// `B G R X`, 4 bytes per pixel; alpha is forced opaque.
    Bgrx,
    /// `B G R A`, 4 bytes per pixel.
    Bgra,
    /// `R G B`, 3 bytes per pixel; alpha is forced opaque.
    Rgb,
    /// `B G R`, 3 bytes per pixel; alpha is forced opaque.
    Bgr,
    /// `Y0 U Y1 V`, 4 bytes per pixel pair (YUY2 / YUYV).
    Yuy2,
}

impl PixelFormat {
    /// Tightly packed bytes per pixel for the fixed-width layouts. YUY2 is
    /// expressed per pixel pair by [`Self::row_bytes`] instead.
    fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba | Self::Rgbx | Self::Bgrx | Self::Bgra => 4,
            Self::Rgb | Self::Bgr => 3,
            Self::Yuy2 => 2,
        }
    }

    /// Minimum number of bytes one row occupies for `width` pixels, ignoring
    /// the producer's (possibly larger) stride.
    fn row_bytes(self, width: u32) -> Option<usize> {
        let width = usize::try_from(width).ok()?;
        match self {
            Self::Yuy2 => width.checked_add(1)?.checked_div(2)?.checked_mul(4),
            _ => width.checked_mul(self.bytes_per_pixel()),
        }
    }
}

/// One negotiated stream format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameFormat {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Producer row stride in bytes (may exceed the packed row length).
    pub stride: usize,
    /// Packed pixel layout.
    pub format: PixelFormat,
}

impl FrameFormat {
    /// Validates the negotiated dimensions, stride, source buffer size and
    /// converted RGBA size before any buffer is read or allocated. Unsupported
    /// or implausible formats are rejected here rather than producing a
    /// zero-sized "successful" capture or an unbounded allocation.
    pub(crate) fn validate(self) -> Result<Self, String> {
        if self.width == 0 || self.height == 0 {
            return Err(format!(
                "portal stream negotiated an empty frame ({}x{})",
                self.width, self.height
            ));
        }
        if self.width > MAX_DIMENSION || self.height > MAX_DIMENSION {
            return Err(format!(
                "portal stream frame {}x{} exceeds the {}px limit",
                self.width, self.height, MAX_DIMENSION
            ));
        }
        let row = self
            .format
            .row_bytes(self.width)
            .ok_or_else(|| "portal stream row length overflowed".to_owned())?;
        if self.stride < row {
            return Err(format!(
                "portal stream stride {} is shorter than the {} required for {}x{}",
                self.stride, row, self.width, self.height
            ));
        }
        let height = usize::try_from(self.height)
            .map_err(|_| "portal stream height does not fit usize".to_owned())?;
        let required = self
            .stride
            .checked_mul(height)
            .ok_or_else(|| "portal stream frame size overflowed".to_owned())?;
        if required > MAX_FRAME_BYTES {
            return Err(format!(
                "portal stream frame needs {required} bytes, above the {MAX_FRAME_BYTES} byte limit"
            ));
        }
        // A packed source can expand when converted: RGB becomes RGBA and
        // YUY2 stores two pixels in four bytes but converts to eight.
        let rgba = self.rgba_bytes()?;
        if rgba > MAX_FRAME_BYTES {
            return Err(format!(
                "portal stream frame {}x{} converts to {rgba} RGBA bytes, above the {MAX_FRAME_BYTES} byte limit",
                self.width, self.height
            ));
        }
        Ok(self)
    }

    pub(crate) fn required_bytes(self) -> Result<usize, String> {
        let height = usize::try_from(self.height)
            .map_err(|_| "portal stream height does not fit usize".to_owned())?;
        // The last row only has to contain its packed pixels, not a full
        // stride's worth of padding.
        let row = self
            .format
            .row_bytes(self.width)
            .ok_or_else(|| "portal stream row length overflowed".to_owned())?;
        self.stride
            .checked_mul(height.saturating_sub(1))
            .and_then(|prefix| prefix.checked_add(row))
            .ok_or_else(|| "portal stream frame size overflowed".to_owned())
    }

    /// Number of bytes in the tightly packed RGBA output.
    pub(crate) fn rgba_bytes(self) -> Result<usize, String> {
        let width = usize::try_from(self.width)
            .map_err(|_| "portal stream width does not fit usize".to_owned())?;
        let height = usize::try_from(self.height)
            .map_err(|_| "portal stream height does not fit usize".to_owned())?;
        width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "portal stream RGBA buffer size overflowed".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(format: PixelFormat, width: u32, height: u32, stride: usize) -> FrameFormat {
        FrameFormat {
            width,
            height,
            stride,
            format,
        }
    }

    #[test]
    fn yuy2_expansion_above_the_limit_is_rejected_before_a_source_exists() {
        // Source: 32_768 stride * 8_192 rows = exactly the 256 MiB input cap.
        // Output: 16_384 * 8_192 * 4 = 512 MiB, twice the allowed RGBA size.
        let error = format(PixelFormat::Yuy2, 16_384, 8_192, 32_768)
            .validate()
            .unwrap_err();
        assert!(error.contains("RGBA"), "{error}");
        assert!(error.contains(&MAX_FRAME_BYTES.to_string()), "{error}");
        assert!(error.contains("16384x8192"), "{error}");
    }

    #[test]
    fn rgb_expansion_above_the_limit_is_rejected_within_the_source_limit() {
        // Source: 49_152 * 4_097 = 201 MiB, under the input cap.
        // Output: 16_384 * 4_097 * 4 = 256 MiB + 16 KiB, over the RGBA cap.
        let format = format(PixelFormat::Rgb, 16_384, 4_097, 49_152);
        assert!(format.stride * usize::try_from(format.height).unwrap() < MAX_FRAME_BYTES);
        let error = format.validate().unwrap_err();
        assert!(error.contains("RGBA"), "{error}");
        assert!(error.contains("above the"), "{error}");
    }

    #[test]
    fn exact_rgba_limit_is_accepted_without_allocating_it() {
        let format = format(PixelFormat::Rgb, 16_384, 4_096, 49_152);
        assert_eq!(format.rgba_bytes().unwrap(), MAX_FRAME_BYTES);
        assert_eq!(format.validate(), Ok(format));
    }

    #[test]
    fn one_more_rgb_row_is_rejected_by_checked_output_size() {
        let format = format(PixelFormat::Rgb, 16_384, 4_097, 49_152);
        assert!(format.rgba_bytes().unwrap() > MAX_FRAME_BYTES);
        assert!(format.validate().is_err());
    }

    #[test]
    fn zero_and_absurd_dimensions_are_rejected() {
        assert!(format(PixelFormat::Rgba, 0, 1, 0).validate().is_err());
        assert!(format(PixelFormat::Rgba, MAX_DIMENSION + 1, 1, 4)
            .validate()
            .is_err());
    }

    #[test]
    fn short_stride_is_rejected() {
        assert!(format(PixelFormat::Rgb, 2, 1, 5).validate().is_err());
    }
}
