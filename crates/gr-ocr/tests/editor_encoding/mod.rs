//! The preset editor's pixel → share encoding
//! (`src/lib/components/preset-editor/pixel-share.ts`), computed the same way
//! (in `f64`, rounded to `f32`), so Rust tests can author thresholds "in
//! pixels" exactly as the editor does. `pixel_share_vectors.rs` pins that the
//! two implementations agree.

#![allow(dead_code)]

/// A floor of `px` pixels as a share of `size`.
pub fn floor_share(px: u32, size: u32) -> f32 {
    if px == 0 {
        return 0.0;
    }
    ((f64::from(px) - 0.5) / f64::from(size)).clamp(0.0, 1.0) as f32
}

/// A ceiling of `px` pixels as a share of `size`.
pub fn ceiling_share(px: u32, size: u32) -> f32 {
    ((f64::from(px) + 0.5) / f64::from(size)).clamp(0.0, 1.0) as f32
}
