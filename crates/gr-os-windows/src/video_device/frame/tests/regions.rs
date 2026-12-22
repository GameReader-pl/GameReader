use super::*;

// Keep the original scalar conversion as an independent reference for cropped rows.
impl RawFrame {
    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let (_, row_bytes) = self.format.packed_layout(self.width, self.height);
        let (x, y) = (x as usize, y as usize);
        match self.format {
            PixelFormat::Bgrx => {
                let i = y * row_bytes + x * 4;
                [self.data[i + 2], self.data[i + 1], self.data[i], 255]
            }
            PixelFormat::Yuy2 => {
                let pair = y * row_bytes + (x / 2) * 4;
                let luma = self.data[pair + (x % 2) * 2];
                yuv_to_rgba(self.matrix, luma, self.data[pair + 1], self.data[pair + 3])
            }
            PixelFormat::Nv12 => {
                let luma = self.data[y * row_bytes + x];
                let chroma = (self.height as usize + y / 2) * row_bytes + (x / 2) * 2;
                yuv_to_rgba(self.matrix, luma, self.data[chroma], self.data[chroma + 1])
            }
        }
    }
}

fn yuv_to_rgba(matrix: YuvMatrix, y: u8, u: u8, v: u8) -> [u8; 4] {
    let (rv, gu, gv, bu) = matrix.coefficients();
    let c = 298 * (i32::from(y) - 16);
    let d = i32::from(u) - 128;
    let e = i32::from(v) - 128;
    let channel = |value: i32| ((value + 128) >> 8).clamp(0, 255) as u8;
    [
        channel(c + rv * e),
        channel(c + gu * d + gv * e),
        channel(c + bu * d),
        255,
    ]
}

#[test]
fn cropped_rows_match_scalar_pixels_for_every_origin_and_width() {
    for format in [PixelFormat::Bgrx, PixelFormat::Yuy2, PixelFormat::Nv12] {
        for (width, height) in [(1, 1), (7, 5), (8, 6)] {
            let (rows, pitch) = format.packed_layout(width, height);
            let data = (0..rows * pitch).map(|i| (i * 73 + i / 3) as u8).collect();
            let mut input = frame(format, width, height, data);
            for matrix in [YuvMatrix::Bt601, YuvMatrix::Bt709] {
                input.matrix = matrix;
                check_crops(&input);
            }
        }
    }
}

fn check_crops(input: &RawFrame) {
    let (width, height) = (input.width, input.height);
    for x in 0..width {
        for y in 0..height {
            for w in 1..=width - x {
                let rect = PixelRect {
                    x: x as i32,
                    y: y as i32,
                    width: w,
                    height: height - y,
                };
                let expected = RgbaImage::from_fn(w, height - y, |dx, dy| {
                    image::Rgba(input.pixel(x + dx, y + dy))
                });
                assert_eq!(
                    input.region_to_rgba(rect),
                    expected,
                    "{width}x{height} {rect:?} {:?} {:?}",
                    input.format,
                    input.matrix
                );
            }
        }
    }
}

#[test]
fn clipped_regions_use_absolute_chroma_coordinates() {
    for format in [PixelFormat::Bgrx, PixelFormat::Yuy2, PixelFormat::Nv12] {
        let (rows, pitch) = format.packed_layout(7, 5);
        let data = (0..rows * pitch).map(|i| (i * 47) as u8).collect();
        let input = frame(format, 7, 5, data);
        for (x, y, width, height) in [(-2, 1, 5, 4), (1, -2, 6, 5)] {
            let rect = PixelRect {
                x,
                y,
                width: 7,
                height: 7,
            };
            let expected = RgbaImage::from_fn(width, height, |dx, dy| {
                image::Rgba(input.pixel(x.max(0) as u32 + dx, y.max(0) as u32 + dy))
            });
            assert_eq!(input.region_to_rgba(rect), expected, "{format:?} {rect:?}");
        }
    }
}
