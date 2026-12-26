//! SDR colours for the preset colour rules, read back from a tone-mapped HDR
//! capture (see [`gr_ocr::SdrColors`]).
//!
//! [`super::tonemap`] puts SDR white near code 227 so highlights stay apart
//! from it. Rules authored on SDR screenshots look for that white at 255 and
//! would reject every frame. These maps undo the shoulder and clip at a chosen
//! paper white, which is what the same picture looks like in SDR.

use gr_ocr::{SdrColorMap, SdrColors};

use super::tonemap::{encode, srgb_oetf, Shoulder};

/// Paper whites games draw HDR text at, most common first: the BT.2408
/// reference, Unreal's 300-nit default, then the usual range of in-game
/// "UI brightness" sliders. None of it follows the Windows SDR brightness.
const PAPER_WHITES_NITS: [f32; 5] = [203.0, 300.0, 160.0, 400.0, 125.0];

/// Builds the maps for a tone curve whose `1.0` is `sdr_white` nits.
pub(super) fn build(sdr_white: f32, shoulder: Shoulder) -> SdrColors {
    let map = |paper_white| color_map(paper_white, sdr_white, shoulder);
    SdrColors::new(map(sdr_white), PAPER_WHITES_NITS.map(map).to_vec())
}

fn color_map(paper_white: f32, sdr_white: f32, shoulder: Shoulder) -> SdrColorMap {
    let gain = sdr_white / paper_white;
    // Rounding to a code must not leave paper white itself a step short of
    // 255: some presets accept exactly that code.
    let white_code = encode(paper_white / sdr_white, shoulder);
    let codes = std::array::from_fn(|code| {
        if code >= usize::from(white_code) {
            return u8::MAX;
        }
        let linear = srgb_eotf(shoulder.invert(code as f32 / 255.0)) * gain;
        (srgb_oetf(linear) * 255.0).round().clamp(0.0, 255.0) as u8
    });
    SdrColorMap::new(paper_white.round() as u16, codes)
}

/// Inverse of [`srgb_oetf`], continued above `1.0` like it.
fn srgb_eotf(encoded: f32) -> f32 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests;
