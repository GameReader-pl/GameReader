// Fits a signal's colour model to colours sampled on the subtitle, and keeps
// the legacy single `tolerance` in step with the model an older app ignores.
import type { HsvTolerance, SubtitleSignal } from "#lib/bindings.ts";
import {
  MAX_HUE_TOLERANCE,
  colorModelOf,
  hsvFromRgb,
  legacyTolerance,
  type ColorModel,
} from "./color-model";
import { medianColor } from "./pixel-sampling";
import type { Rgb } from "./signal-color";

/** Margin added to the largest spread of a multi-point sample. */
export const MULTI_POINT_TOLERANCE_MARGIN = 2;

/** The tolerance fields a sample writes; the colour model they belong to. */
export type SignalFit = Pick<SubtitleSignal, "tolerance" | "tolerance_rgb" | "hsv">;

const clamp = (value: number, max: number) => Math.min(max, value + MULTI_POINT_TOLERANCE_MARGIN);

function channelSpreads(points: readonly Rgb[], color: Rgb): [number, number, number] {
  const spread: [number, number, number] = [0, 0, 0];
  for (const point of points) {
    for (let i = 0; i < 3; i++) spread[i] = Math.max(spread[i], Math.abs(point[i] - color[i]));
  }
  return spread;
}

function hsvSpread(points: readonly Rgb[], color: Rgb): HsvTolerance {
  const target = hsvFromRgb(color[0], color[1], color[2]);
  let hue = 0;
  let saturation = 0;
  let value = 0;
  for (const point of points) {
    const hsv = hsvFromRgb(point[0], point[1], point[2]);
    value = Math.max(value, Math.abs(hsv.value - target.value));
    saturation = Math.max(saturation, Math.abs(hsv.saturation - target.saturation));
    // The matcher ignores hue when either colour is grey; so does the fit.
    if (hsv.saturation > 0 && target.saturation > 0) {
      const gap = Math.abs(hsv.hue - target.hue);
      hue = Math.max(hue, Math.min(gap, 360 - gap));
    }
  }
  return {
    hue: clamp(hue, MAX_HUE_TOLERANCE),
    saturation: clamp(saturation, 255),
    value: clamp(value, 255),
  };
}

/**
 * Colour and tolerance for points sampled on the subtitle, in `model`: the
 * per-channel median, and the largest deviation from it plus a small margin,
 * so every sampled point matches. `fit` is `null` for a single point — one
 * pixel says nothing about the spread, so the signal keeps its own.
 */
export function fitPoints(
  points: readonly Rgb[],
  model: ColorModel,
): { color: Rgb; fit: SignalFit | null } {
  const color = medianColor(points);
  if (points.length < 2) return { color, fit: null };
  if (model === "hsv") {
    const hsv = hsvSpread(points, color);
    return { color, fit: { tolerance: legacyTolerance({ color, tolerance: 0, hsv }), hsv } };
  }
  const spread = channelSpreads(points, color).map((s) => clamp(s, 255)) as [
    number,
    number,
    number,
  ];
  if (model === "rgb")
    return { color, fit: { tolerance: Math.max(...spread), tolerance_rgb: spread } };
  return { color, fit: { tolerance: Math.max(...spread) } };
}

/**
 * Rewrites `tolerance` from the R/G/B or HSV model so an app that predates
 * them applies a tolerance at least as wide. The single-tolerance cube is
 * returned unchanged: its `tolerance` is the model.
 */
export function withLegacyTolerance(signal: SubtitleSignal): SubtitleSignal {
  if (colorModelOf(signal) === "cube") return signal;
  return { ...signal, tolerance: legacyTolerance(signal) };
}

/** `signal` with a sampled colour and, from a multi-point sample, its fit. */
export function withSample(
  signal: SubtitleSignal,
  color: Rgb,
  fit: SignalFit | null,
): SubtitleSignal {
  const next: SubtitleSignal = { ...signal, color: [...color], ...(fit ?? {}) };
  return withLegacyTolerance(next);
}

/** `signal` switched to `model`, seeding the new model from the current one. */
export function withColorModel(signal: SubtitleSignal, model: ColorModel): SubtitleSignal {
  const next: SubtitleSignal = { ...signal };
  delete next.tolerance_rgb;
  delete next.hsv;
  const wide = legacyTolerance(signal);
  if (model === "cube") return { ...next, tolerance: wide };
  if (model === "rgb") {
    const seed = signal.tolerance_rgb ?? [wide, wide, wide];
    return withLegacyTolerance({ ...next, tolerance_rgb: [...seed] });
  }
  return withLegacyTolerance({ ...next, hsv: signal.hsv ?? DEFAULT_HSV_TOLERANCE });
}

/** Starting HSV box: a narrow hue, a generous brightness swing. */
export const DEFAULT_HSV_TOLERANCE: HsvTolerance = { hue: 12, saturation: 60, value: 70 };

/** Below this saturation a target is grey enough that its hue means little. */
export const LOW_SATURATION = 40;

/** Whether the HSV model is a poor fit for `signal`'s colour (white, grey). */
export function hsvTargetIsGrey(signal: SubtitleSignal): boolean {
  return hsvFromRgb(signal.color[0], signal.color[1], signal.color[2]).saturation < LOW_SATURATION;
}
