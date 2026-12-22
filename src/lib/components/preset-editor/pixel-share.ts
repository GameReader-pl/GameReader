// Pixel ↔ share conversion for thresholds the editor shows in pixels but
// `preset.json` stores as shares of the ROI, so one preset still works at any
// resolution.
//
// The guarantee: on the screenshot whose size is passed in, the runtime
// applies exactly the pixel count the author typed. Two rules make that hold:
//
// 1. Decoding mirrors the runtime. `pxFromShare` is `gr_core`'s `ratio_of`:
//    the `f32` share widened to `f64`, multiplied, then `ceil` for a floor or
//    `floor` for a ceiling.
// 2. Encoding stores a midpoint. A floor of N px is `(N − 0.5) / size`, a
//    ceiling `(N + 0.5) / size`. The `f32` rounding error is relative to the
//    value (≈ N × 6e-8), far inside the half pixel, so `ceil`/`floor` lands on
//    N for every N below `EXACT_PX_LIMIT`. Every encoded share is still
//    checked by decoding it; above the limit the nearest expressible count is
//    kept, and the field always shows what the runtime will apply.
//
// Line heights use the same pair: `line_appearance`'s gate compares
// `height / roi_height` with `min_ratio ≤ r ≤ max_ratio`, and a midpoint makes
// both ends inclusive at exactly N and M pixels.
//
// Centre bands are edges in the prepared image (`center_line_filter::keep`),
// inclusive on both sides. They are stored a quarter pixel outside the typed
// edges so a box touching an edge is kept and one a pixel short is not.
import type { RoiPreset } from "#lib/bindings.ts";
import { UI_SCALE, isAnchored, mapSpecToFramePx, stretchGeometry } from "./roi-geometry";

export type Rounding = "up" | "down";

/**
 * Every pixel count below this is stored exactly (2²², where one `f32` step
 * of a share near the value is still under half a pixel). Larger counts — a
 * mask of millions of pixels — land on the nearest one a share can express.
 */
export const EXACT_PX_LIMIT = 4_194_304;

type FrameSize = { width: number; height: number };

/** The ROI's crop in pixels on one frame, plus that frame. */
export type RoiPixelSize = {
  width: number;
  height: number;
  area: number;
  frame: FrameSize;
  /**
   * How the area, and so every pixel threshold, follows another resolution:
   * proportionally, not at all (a fixed-size interface), or per axis.
   */
  scaling: "with_resolution" | "fixed" | "stretch";
};

const f32 = new Float32Array(1);
const f32Bits = new Uint32Array(f32.buffer);

/** The next `f32` after `value` towards `+∞` (`direction` 1) or `-∞` (−1). */
function stepF32(value: number, direction: 1 | -1): number {
  f32[0] = value;
  if (f32[0] === 0) {
    return direction > 0 ? 1.401298464324817e-45 : -1.401298464324817e-45;
  }
  const positive = f32[0] > 0;
  f32Bits[0] += positive === direction > 0 ? 1 : -1;
  return f32[0];
}

const clampShare = (share: number): number => Math.min(1, Math.max(0, share));

/** `gr_core`'s `ratio_of`: the pixels a stored share means on `size`. */
export function pxFromShare(ratio: number, size: number, rounding: Rounding): number {
  const exact = clampShare(Math.fround(ratio)) * size;
  return rounding === "up" ? Math.ceil(exact) : Math.floor(exact);
}

function encode(px: number, size: number, rounding: Rounding): number {
  const target = Math.min(size, Math.max(0, Math.round(px)));
  if (rounding === "up" && target === 0) return 0;
  const offset = rounding === "up" ? -0.5 : 0.5;
  let share = Math.fround(clampShare((target + offset) / size));
  // Below EXACT_PX_LIMIT the midpoint always round-trips. Above it one `f32`
  // step can be worth more than a pixel, so the nearest share that does is
  // kept; the field shows the decoded value, never the typed one.
  let best = share;
  let bestMiss = Math.abs(pxFromShare(share, size, rounding) - target);
  for (let guard = 0; guard < 8 && bestMiss > 0; guard += 1) {
    const back = pxFromShare(share, size, rounding);
    share = Math.fround(clampShare(stepF32(share, back < target ? 1 : -1)));
    const miss = Math.abs(pxFromShare(share, size, rounding) - target);
    if (miss < bestMiss) {
      best = share;
      bestMiss = miss;
    }
  }
  return best;
}

/** A floor of `px` pixels as a share of `size`; `ceil` brings it back. */
export function floorShareFromPx(px: number, size: number): number {
  return encode(px, size, "up");
}

/** A ceiling of `px` pixels as a share of `size`; `floor` brings it back. */
export function ceilingShareFromPx(px: number, size: number): number {
  return encode(px, size, "down");
}

/** The pixels a stored floor share means on `size`. */
export function floorPxFromShare(ratio: number, size: number): number {
  return pxFromShare(ratio, size, "up");
}

/** The pixels a stored ceiling share means on `size`. */
export function ceilingPxFromShare(ratio: number, size: number): number {
  return pxFromShare(ratio, size, "down");
}

/** `(h / roiHeight) as f32`, the share `line_appearance` measures a line at. */
const lineShare = (h: number, roiHeight: number): number => Math.fround(h / roiHeight);

/**
 * The shortest line, in whole pixels, that a stored `min_ratio` keeps: the
 * smallest `h` with `f32(h / roiHeight) ≥ f32(min_ratio)`, the comparison
 * `line_appearance` makes. Decoding through the gate's own comparison (not a
 * rounded product) keeps learned or hand-written shares honest too.
 */
export function heightMinPxFromShare(ratio: number, roiHeight: number): number {
  const min = Math.fround(clampShare(ratio));
  let h = Math.max(0, Math.floor(min * roiHeight) - 1);
  while (h <= roiHeight && lineShare(h, roiHeight) < min) h += 1;
  return Math.min(h, roiHeight);
}

/** The tallest line a stored `max_ratio` keeps: the largest `h` with `f32(h / roiHeight) ≤ f32(max_ratio)`. */
export function heightMaxPxFromShare(ratio: number, roiHeight: number): number {
  const max = Math.fround(clampShare(ratio));
  let h = Math.min(roiHeight, Math.ceil(max * roiHeight) + 1);
  while (h > 0 && lineShare(h, roiHeight) > max) h -= 1;
  return h;
}

/** A line-height minimum of `px` pixels; `heightMinPxFromShare` brings it back. */
export function heightMinShareFromPx(px: number, roiHeight: number): number {
  return floorShareFromPx(px, roiHeight);
}

/** A line-height maximum of `px` pixels; `heightMaxPxFromShare` brings it back. */
export function heightMaxShareFromPx(px: number, roiHeight: number): number {
  return ceilingShareFromPx(px, roiHeight);
}

/**
 * The ROI's crop on `frame`, the screenshot the author is looking at, else on
 * the anchored reference frame. This is the crop the runtime takes at that
 * resolution, so a pixel value shown for it is exact there. `null` without
 * either size.
 */
export function roiPixelSize(roi: RoiPreset, frame: FrameSize | null): RoiPixelSize | null {
  const geometry = roi.geometry ?? stretchGeometry();
  const size = frame ?? (isAnchored(geometry) ? geometry.reference : null);
  if (!size || size.width < 1 || size.height < 1) return null;
  const px = mapSpecToFramePx(roi.rect, geometry, size.width, size.height);
  if (px.width < 1 || px.height < 1) return null;
  return {
    width: px.width,
    height: px.height,
    area: px.width * px.height,
    frame: { width: size.width, height: size.height },
    scaling: !isAnchored(geometry)
      ? "stretch"
      : geometry.ui_scale === UI_SCALE.Fixed
        ? "fixed"
        : "with_resolution",
  };
}

/** `"1920×1080"`. */
export function formatFrame(frame: FrameSize): string {
  return `${frame.width}×${frame.height}`;
}
