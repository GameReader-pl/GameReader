// TS mirror of gr-core's colour tests: `SubtitleSignal::matches` (HSV, R/G/B
// or the single-tolerance cube), `Hsv::from_rgb`, `luma` and
// `OutlineRule::is_outline`. Integer arithmetic throughout, truncating like
// Rust's `/`, so the editor and the gate agree pixel for pixel. Pinned by the
// shared vectors in `crates/gr-ocr/tests/fixtures/signal_mask_vectors.json`.
import type { HsvTolerance, OutlineRule, SubtitleSignal } from "#lib/bindings.ts";

export type Hsv = { hue: number; saturation: number; value: number };

/** Largest hue tolerance (`MAX_HUE_TOLERANCE`): half the colour wheel. */
export const MAX_HUE_TOLERANCE = 180;
/** Largest outline search radius (`MAX_OUTLINE_RADIUS`). */
export const MAX_OUTLINE_RADIUS = 3;

export function hsvFromRgb(r: number, g: number, b: number): Hsv {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  const saturation = max === 0 ? 0 : Math.trunc((255 * delta) / max);
  let hue = 0;
  if (delta !== 0) {
    let raw: number;
    if (max === r) raw = Math.trunc((60 * (g - b)) / delta);
    else if (max === g) raw = 120 + Math.trunc((60 * (b - r)) / delta);
    else raw = 240 + Math.trunc((60 * (r - g)) / delta);
    hue = ((raw % 360) + 360) % 360;
  }
  return { hue, saturation, value: max };
}

export function hsvMatches(tolerance: HsvTolerance, target: Hsv, pixel: Hsv): boolean {
  if (Math.abs(pixel.value - target.value) > tolerance.value) return false;
  if (Math.abs(pixel.saturation - target.saturation) > tolerance.saturation) return false;
  if (target.saturation === 0 || pixel.saturation === 0) return true;
  const gap = Math.abs(pixel.hue - target.hue);
  return Math.min(gap, 360 - gap) <= tolerance.hue;
}

/** The colour test of `SubtitleSignal::matches` (no outline). */
export function signalMatches(signal: SubtitleSignal, r: number, g: number, b: number): boolean {
  const [sr, sg, sb] = signal.color;
  if (signal.hsv) {
    return hsvMatches(signal.hsv, hsvFromRgb(sr, sg, sb), hsvFromRgb(r, g, b));
  }
  const [tr, tg, tb] = signal.tolerance_rgb ?? [
    signal.tolerance,
    signal.tolerance,
    signal.tolerance,
  ];
  return Math.abs(r - sr) <= tr && Math.abs(g - sg) <= tg && Math.abs(b - sb) <= tb;
}

/** `(77 r + 150 g + 29 b) >> 8`, like gr-core's `luma`. */
export function luma(r: number, g: number, b: number): number {
  return (77 * r + 150 * g + 29 * b) >> 8;
}

export function isOutline(
  rule: OutlineRule,
  centre: readonly number[],
  neighbour: readonly number[],
): boolean {
  if (rule.color) {
    const t = rule.tolerance ?? 0;
    return rule.color.every((channel, i) => Math.abs(neighbour[i] - channel) <= t);
  }
  const contrast = Math.abs(
    luma(centre[0], centre[1], centre[2]) - luma(neighbour[0], neighbour[1], neighbour[2]),
  );
  return contrast >= (rule.min_contrast ?? 0);
}

/** Which colour model a signal uses; HSV wins like in Rust. */
export type ColorModel = "cube" | "rgb" | "hsv";

export function colorModelOf(signal: SubtitleSignal): ColorModel {
  if (signal.hsv) return "hsv";
  if (signal.tolerance_rgb) return "rgb";
  return "cube";
}

/**
 * The single `tolerance` an older app should apply for this signal: never
 * narrower than the model in use. For R/G/B it is the widest channel; for HSV
 * a bound on how far any channel can move inside the HSV box.
 */
export function legacyTolerance(signal: SubtitleSignal): number {
  if (signal.hsv) {
    const { hue, saturation, value } = signal.hsv;
    const target = hsvFromRgb(signal.color[0], signal.color[1], signal.color[2]);
    const brightest = Math.min(255, target.value + value);
    const chroma = (brightest * Math.min(255, target.saturation + saturation)) / 255;
    const swing = value + (brightest * saturation) / 255 + chroma * Math.min(1, hue / 60);
    return Math.min(255, Math.ceil(swing));
  }
  if (signal.tolerance_rgb) return Math.max(...signal.tolerance_rgb);
  return signal.tolerance;
}

/** Short Polish description of the colour tolerance, e.g. for a status line. */
export function describeTolerance(signal: SubtitleSignal): string {
  if (signal.hsv) {
    const { hue, saturation, value } = signal.hsv;
    return `HSV ±${hue}° / S ±${saturation} / V ±${value}`;
  }
  if (signal.tolerance_rgb) return `tolerancja R/G/B ${signal.tolerance_rgb.join("/")}`;
  return `tolerancja ${signal.tolerance}`;
}
