//! Shared SDR channel conversion for desktop and capture-card rows.

pub(crate) fn write_rgba_row(src: &[u8], dst: &mut [u8], force_opaque: bool) {
    debug_assert_eq!(src.len(), dst.len());
    let pixels = src.as_chunks::<4>().0;
    let output = dst.as_chunks_mut::<4>().0;
    let alpha = if force_opaque { 0xff00_0000 } else { 0 };
    for (out, &pixel) in output.iter_mut().zip(pixels) {
        // Keep green and alpha in place. A half-word rotation exchanges
        // blue and red without requiring aligned loads from the mapped row.
        let bgra = u32::from_le_bytes(pixel);
        let rgba = (bgra & 0xff00_ff00) | (bgra.rotate_left(16) & 0x00ff_00ff) | alpha;
        *out = rgba.to_le_bytes();
    }
}
