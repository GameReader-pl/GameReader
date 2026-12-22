use super::*;

mod regions;

fn frame(format: PixelFormat, width: u32, height: u32, data: Vec<u8>) -> RawFrame {
    RawFrame {
        format,
        matrix: YuvMatrix::Bt709,
        width,
        height,
        data,
    }
}

#[test]
fn packed_layout_counts_nv12_chroma_rows() {
    assert_eq!(PixelFormat::Nv12.packed_layout(4, 2), (3, 4));
    assert_eq!(PixelFormat::Nv12.packed_layout(3, 3), (5, 4));
    assert_eq!(PixelFormat::Yuy2.packed_layout(3, 1), (1, 8));
    assert_eq!(PixelFormat::Bgrx.packed_layout(3, 1), (1, 12));
}

#[test]
fn studio_range_black_and_white_map_to_full_range() {
    for matrix in [YuvMatrix::Bt601, YuvMatrix::Bt709] {
        let mut input = frame(PixelFormat::Yuy2, 2, 1, vec![16, 128, 235, 128]);
        input.matrix = matrix;
        let image = input.to_rgba();
        assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [255, 255, 255, 255]);
    }
}

#[test]
fn bt709_red_is_red() {
    // BT.709 limited-range pure red: Y=63, U=102, V=240.
    let red = frame(PixelFormat::Yuy2, 2, 1, vec![63, 102, 63, 240]);
    let [r, g, b, _] = red.to_rgba().get_pixel(0, 0).0;
    assert!(r > 250 && g < 5 && b < 5, "{r} {g} {b}");
}

#[test]
fn bgrx_region_swaps_channels() {
    let data = vec![1, 2, 3, 0, 10, 20, 30, 0];
    let image = frame(PixelFormat::Bgrx, 2, 1, data).region_to_rgba(PixelRect {
        x: 1,
        y: 0,
        width: 5,
        height: 5,
    });
    assert_eq!(image.dimensions(), (1, 1));
    assert_eq!(image.get_pixel(0, 0).0, [30, 20, 10, 255]);
}

#[test]
fn yuy2_pixels_share_chroma_per_pair() {
    let data = vec![16, 128, 235, 160, 16, 128, 235, 128];
    let image = frame(PixelFormat::Yuy2, 4, 1, data).to_rgba();
    assert_eq!(image.get_pixel(0, 0).0, [57, 0, 0, 255]);
    assert_eq!(image.get_pixel(1, 0).0, [255, 238, 255, 255]);
    assert_eq!(image.get_pixel(2, 0).0, [0, 0, 0, 255]);
    assert_eq!(image.get_pixel(3, 0).0, [255, 255, 255, 255]);
}

#[test]
fn nv12_reads_chroma_from_the_plane_below_luma() {
    // 2x2 luma (black, white / white, black) + one UV pair (neutral).
    let data = vec![16, 235, 235, 16, 128, 128];
    let image = frame(PixelFormat::Nv12, 2, 2, data).to_rgba();
    assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(image.get_pixel(1, 0).0, [255, 255, 255, 255]);
    assert_eq!(image.get_pixel(0, 1).0, [255, 255, 255, 255]);
}

#[test]
fn region_outside_frame_is_a_black_pixel() {
    let image = frame(PixelFormat::Bgrx, 1, 1, vec![9, 9, 9, 0]).region_to_rgba(PixelRect {
        x: 5,
        y: 5,
        width: 2,
        height: 2,
    });
    assert_eq!(image.dimensions(), (1, 1));
    assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 255]);
}
