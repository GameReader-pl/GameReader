use super::YuvMatrix;

// Both formats supply pairs in Y0 U Y1 V order. Only the two crop edges
// can use a single luma sample from a pair.
pub(super) fn write_row(
    matrix: YuvMatrix,
    left: usize,
    mut pairs: impl Iterator<Item = [u8; 4]>,
    dst: &mut [u8],
) {
    let (rv, gu, gv, bu) = matrix.coefficients();
    let convert = |[y0, u, y1, v]: [u8; 4]| {
        let d = i32::from(u) - 128;
        let e = i32::from(v) - 128;
        let chroma = [rv * e + 128, gu * d + gv * e + 128, bu * d + 128];
        let pixel = |y: u8| {
            let luma = 298 * (i32::from(y) - 16);
            let [r, g, b] = chroma.map(|c| ((luma + c) >> 8).clamp(0, 255) as u8);
            [r, g, b, 255]
        };
        [pixel(y0), pixel(y1)]
    };

    let pixels = dst.as_chunks_mut::<4>().0;
    let (leading, rest) = pixels.split_at_mut(left % 2);
    if let [first] = leading {
        *first = convert(pairs.next().expect("leading chroma pair"))[1];
    }
    let (whole, trailing) = rest.as_chunks_mut::<2>();
    for (out, pair) in whole.iter_mut().zip(pairs.by_ref()) {
        *out = convert(pair);
    }
    if let [last] = trailing {
        *last = convert(pairs.next().expect("trailing chroma pair"))[0];
    }
}
