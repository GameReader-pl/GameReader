// Compiled, allocation-free forms of the colour and outline tests in
// `color-model.ts`, for the per-pixel loops that paint the mask and the match
// highlight. A ROI of 2560×430 is 1.1 M pixels repainted on every slider step
// or pointer move, so the target colour, its HSV and the tolerance box are
// worked out once per signal here instead of once per pixel. Results are
// identical to `signalMatches` / `isOutline` (pinned by the shared vectors and
// `signal-matcher.test.ts`).
import type { OutlineRule, SubtitleSignal } from "#lib/bindings.ts";
import { hsvFromRgb, luma } from "./color-model";
import type { PixelRect } from "./roi-geometry";

export type ColorTest = (r: number, g: number, b: number) => boolean;

/** `signalMatches(signal, r, g, b)`, with everything per-signal precomputed. */
export function compileColorTest(signal: SubtitleSignal): ColorTest {
  const [sr, sg, sb] = signal.color;
  if (signal.hsv) {
    const { hue: th, saturation: ts, value: tv } = signal.hsv;
    const target = hsvFromRgb(sr, sg, sb);
    return (r, g, b) => {
      const max = r > g ? (r > b ? r : b) : g > b ? g : b;
      if (Math.abs(max - target.value) > tv) return false;
      const min = r < g ? (r < b ? r : b) : g < b ? g : b;
      const delta = max - min;
      const saturation = max === 0 ? 0 : Math.trunc((255 * delta) / max);
      if (Math.abs(saturation - target.saturation) > ts) return false;
      if (target.saturation === 0 || saturation === 0) return true;
      let raw: number;
      if (max === r) raw = Math.trunc((60 * (g - b)) / delta);
      else if (max === g) raw = 120 + Math.trunc((60 * (b - r)) / delta);
      else raw = 240 + Math.trunc((60 * (r - g)) / delta);
      const hue = ((raw % 360) + 360) % 360;
      const gap = Math.abs(hue - target.hue);
      return (gap < 360 - gap ? gap : 360 - gap) <= th;
    };
  }
  const [tr, tg, tb] = signal.tolerance_rgb ?? [
    signal.tolerance,
    signal.tolerance,
    signal.tolerance,
  ];
  // Inclusive box as bounds: two comparisons per channel, no `Math.abs`.
  const rLo = sr - tr;
  const rHi = sr + tr;
  const gLo = sg - tg;
  const gHi = sg + tg;
  const bLo = sb - tb;
  const bHi = sb + tb;
  return (r, g, b) => r >= rLo && r <= rHi && g >= gLo && g <= gHi && b >= bLo && b <= bHi;
}

/**
 * Whether some other pixel within the rule's radius, inside `rect`, is an
 * outline pixel for the centre at `(x, y)` (crop-relative). Reads `data`
 * (the full frame, `frameWidth` wide) directly.
 */
export type OutlineTest = (
  data: Uint8ClampedArray,
  frameWidth: number,
  rect: PixelRect,
  x: number,
  y: number,
  r: number,
  g: number,
  b: number,
) => boolean;

export function compileOutlineTest(rule: OutlineRule): OutlineTest {
  const radius = rule.radius;
  const color = rule.color;
  const tolerance = rule.tolerance ?? 0;
  const minContrast = rule.min_contrast ?? 0;
  return (data, frameWidth, rect, x, y, r, g, b) => {
    const centreLuma = luma(r, g, b);
    const y0 = Math.max(0, y - radius);
    const y1 = Math.min(rect.height - 1, y + radius);
    const x0 = Math.max(0, x - radius);
    const x1 = Math.min(rect.width - 1, x + radius);
    for (let ny = y0; ny <= y1; ny++) {
      const row = ((rect.y + ny) * frameWidth + rect.x) * 4;
      for (let nx = x0; nx <= x1; nx++) {
        if (nx === x && ny === y) continue;
        const i = row + nx * 4;
        const nr = data[i];
        const ng = data[i + 1];
        const nb = data[i + 2];
        if (color) {
          if (
            Math.abs(nr - color[0]) <= tolerance &&
            Math.abs(ng - color[1]) <= tolerance &&
            Math.abs(nb - color[2]) <= tolerance
          ) {
            return true;
          }
        } else if (Math.abs(centreLuma - luma(nr, ng, nb)) >= minContrast) {
          return true;
        }
      }
    }
    return false;
  };
}

/** A signal's colour test and, when it has one, its outline test. */
export type CompiledSignal = { color: ColorTest; outline: OutlineTest | null };

export function compileSignal(signal: SubtitleSignal): CompiledSignal {
  return {
    color: compileColorTest(signal),
    outline: signal.outline ? compileOutlineTest(signal.outline) : null,
  };
}
