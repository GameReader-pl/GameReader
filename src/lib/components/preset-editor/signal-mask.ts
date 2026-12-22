// TS mirror of `gr_ocr::signal_mask::evaluate` and the `SubtitleDetectionConfig`
// floor/ceiling rules in gr-core. The preset editor uses it to paint the full
// mask over the frame; the backend's `signal_diagnostics` stay authoritative.
// `crates/gr-ocr/tests/fixtures/signal_mask_vectors.json` is read by both the
// Rust and the Vitest suites so the two implementations cannot drift.
import type {
  MaskTerm,
  SignalGateVerdict,
  SubtitleDetectionConfig,
  SubtitleSignal,
  TermDiagnostics,
} from "#lib/bindings.ts";
import type { FrameBuffer } from "./pixel-sampling";
import type { PixelRect } from "./roi-geometry";
import { signalMatches } from "./color-model";
import { compileColorTest, compileSignal } from "./signal-matcher";
import { ceilingPxFromShare, floorPxFromShare } from "./pixel-share";

export { signalMatches } from "./color-model";

export type MaskEvaluation = {
  perSignal: number[];
  union: number;
  excluded: number;
  total: number;
  floor: number;
  ceilings: (number | null)[];
  /** Term figures per variant (`SignalEvaluation::variants`); empty without variants. */
  variants: TermDiagnostics[][];
  verdict: SignalGateVerdict;
};

export function isExcluded(cfg: SubtitleDetectionConfig, r: number, g: number, b: number): boolean {
  return (cfg.exclude ?? []).some((s) => signalMatches(s, r, g, b));
}

/** A term's floor in pixels (`MaskTerm::floor_pixels`). */
export function termFloorPixels(term: MaskTerm, total: number): number {
  return floorPxFromShare(term.min_ratio ?? 0, total);
}

/** A term's ceiling in pixels, `null` without one (`MaskTerm::ceiling_pixels`). */
export function termCeilingPixels(term: MaskTerm, total: number): number | null {
  return term.max_ratio == null ? null : ceilingPxFromShare(term.max_ratio, total);
}

/** Whether one measured term lies within its bounds (`TermEvaluation::holds`). */
export function termHolds(term: TermDiagnostics): boolean {
  return term.count >= term.floor && (term.ceiling === null || term.count <= term.ceiling);
}

/** The floor in pixels for a ROI of `total` pixels (`floor_pixels`). */
export function floorPixels(cfg: SubtitleDetectionConfig, total: number): number {
  const ratio = cfg.min_ratio;
  return ratio == null ? cfg.min_signal_pixels : floorPxFromShare(ratio, total);
}

/** A signal's ceiling in pixels, `null` without `max_ratio` (`ceiling_pixels`). */
export function ceilingPixels(signal: SubtitleSignal, total: number): number | null {
  const ratio = signal.max_ratio;
  return ratio == null ? null : ceilingPxFromShare(ratio, total);
}

function verdictOf(cfg: SubtitleDetectionConfig, e: MaskEvaluation): SignalGateVerdict {
  const crossed = e.perSignal.findIndex((count, i) => {
    const ceiling = e.ceilings[i];
    return ceiling !== null && count > ceiling;
  });
  if (crossed >= 0) return { kind: "above_ceiling", signal: crossed };
  if ((cfg.variants ?? []).length > 0) {
    const held = e.variants.some((terms) => terms.every(termHolds));
    return held ? { kind: "pass" } : { kind: "no_variant" };
  }
  if (e.floor === 0) return { kind: "pass" };
  if (e.perSignal.length === 0) return { kind: "below_floor" };
  const met =
    cfg.combinator === "any" ? e.union >= e.floor : e.perSignal.every((count) => count >= e.floor);
  return met ? { kind: "pass" } : { kind: "below_floor" };
}

function emptyEvaluation(cfg: SubtitleDetectionConfig, total: number): MaskEvaluation {
  const signals = cfg.signals ?? [];
  return {
    perSignal: signals.map(() => 0),
    union: 0,
    excluded: 0,
    total,
    floor: floorPixels(cfg, total),
    ceilings: signals.map((s) => ceilingPixels(s, total)),
    variants: (cfg.variants ?? []).map((v) =>
      v.terms.map((t) => ({
        count: 0,
        floor: termFloorPixels(t, total),
        ceiling: termCeilingPixels(t, total),
      })),
    ),
    verdict: { kind: "pass" },
  };
}

/**
 * Evaluates row-major RGB pixels `width` wide (one row by default) — the
 * shape of the shared vectors.
 */
export function evaluatePixels(
  cfg: SubtitleDetectionConfig,
  pixels: readonly (readonly [number, number, number])[],
  width = pixels.length,
): MaskEvaluation {
  const data = new Uint8ClampedArray(pixels.length * 4);
  pixels.forEach(([r, g, b], i) => data.set([r, g, b, 255], i * 4));
  const height = width > 0 ? pixels.length / width : 0;
  const frame: FrameBuffer = { data, width, height };
  return paintSignalMask(cfg, frame, { x: 0, y: 0, width, height }, null);
}

/** Grey for excluded pixels; the signals take `SIGNAL_MASK_PALETTE` in order. */
export const EXCLUDED_MASK_COLOR = [150, 150, 150, 190] as const;
export const SIGNAL_MASK_PALETTE = [
  [255, 0, 255, 170],
  [0, 220, 255, 170],
  [255, 200, 0, 170],
  [80, 255, 80, 170],
] as const;

/**
 * Evaluates `rect` of `frame` and, when given `out` (RGBA, `rect.width ×
 * rect.height`), paints it: each pixel takes the palette colour of the first
 * signal it counts for, grey when excluded, transparent otherwise.
 */
export function paintSignalMask(
  cfg: SubtitleDetectionConfig,
  frame: FrameBuffer,
  rect: PixelRect,
  out: Uint8ClampedArray | null,
): MaskEvaluation {
  const signals = cfg.signals ?? [];
  const result = emptyEvaluation(cfg, rect.width * rect.height);
  const compiled = signals.map(compileSignal);
  // Terms flattened, each with the signals it counts and its figures.
  const terms = result.variants.flatMap((figures, v) =>
    figures.map((figure, t) => ({ signals: cfg.variants![v].terms[t].signals, figure })),
  );
  const hitNow = new Uint8Array(signals.length);
  const excludes = (cfg.exclude ?? []).map(compileColorTest);
  const perSignal = result.perSignal;
  const { data, width: frameWidth } = frame;
  // Colour verdicts for the last colour seen. Subtitle and background areas
  // are runs of one colour, so most pixels skip every colour test.
  const colourHits = new Uint8Array(signals.length);
  let lastKey = -1;
  let lastExcluded = false;
  let lastAny = false;
  let union = 0;
  let excluded = 0;
  for (let row = 0; row < rect.height; row++) {
    let i = ((rect.y + row) * frameWidth + rect.x) * 4;
    let d = row * rect.width * 4;
    for (let col = 0; col < rect.width; col++, i += 4, d += 4) {
      const r = data[i];
      const g = data[i + 1];
      const b = data[i + 2];
      const key = (r << 16) | (g << 8) | b;
      if (key !== lastKey) {
        lastKey = key;
        lastExcluded = false;
        for (const test of excludes) {
          if (test(r, g, b)) {
            lastExcluded = true;
            break;
          }
        }
        lastAny = false;
        for (let s = 0; s < compiled.length; s++) {
          const hit = !lastExcluded && compiled[s].color(r, g, b);
          colourHits[s] = hit ? 1 : 0;
          if (hit) lastAny = true;
        }
      }
      if (lastExcluded) {
        excluded++;
        if (out) out.set(EXCLUDED_MASK_COLOR, d);
        continue;
      }
      let first = -1;
      if (lastAny) {
        for (let s = 0; s < compiled.length; s++) {
          if (colourHits[s] === 0) continue;
          const outline = compiled[s].outline;
          if (outline && !outline(data, frameWidth, rect, col, row, r, g, b)) continue;
          perSignal[s]++;
          hitNow[s] = 1;
          if (first < 0) first = s;
        }
      }
      if (first < 0) {
        if (out) out[d + 3] = 0;
        continue;
      }
      union++;
      for (const term of terms) {
        if (term.signals.some((s) => hitNow[s] === 1)) term.figure.count++;
      }
      hitNow.fill(0);
      if (out) out.set(SIGNAL_MASK_PALETTE[first % SIGNAL_MASK_PALETTE.length], d);
    }
  }
  result.union = union;
  result.excluded = excluded;
  result.verdict = verdictOf(cfg, result);
  return result;
}
