import type { SubtitleSignal } from "#lib/bindings.ts";
import type { Rgb } from "./signal-color";
import { compileSignal } from "./signal-matcher";
import type { PixelRect } from "./roi-geometry";

/** Square sample sizes the screenshot sampler offers (1 px, 3×3, 5×5). */
export const SAMPLE_SIZES = [1, 3, 5] as const;
export type SampleSize = (typeof SAMPLE_SIZES)[number];

/** Loupe radius in source pixels: the loupe shows a `(2r+1)²` grid. */
export const LOUPE_RADIUS = 5;

/** Raw RGBA bytes of one decoded frame, row-major. */
export type FrameBuffer = {
  data: Uint8ClampedArray;
  width: number;
  height: number;
};

/** Clamped source rectangle a `size`-square sample centred on `(x, y)` reads. */
export function sampleArea(x: number, y: number, size: SampleSize, width: number, height: number) {
  const half = Math.floor(size / 2);
  const x0 = Math.max(0, x - half);
  const y0 = Math.max(0, y - half);
  const x1 = Math.min(width - 1, x + half);
  const y1 = Math.min(height - 1, y + half);
  return { x: x0, y: y0, width: x1 - x0 + 1, height: y1 - y0 + 1 };
}

/** Per-channel median of a non-empty colour list (lower median for even counts). */
export function medianColor(colors: readonly Rgb[]): Rgb {
  const channel = (i: number) => {
    const values = colors.map((c) => c[i]).sort((a, b) => a - b);
    return values[Math.floor((values.length - 1) / 2)] ?? 0;
  };
  return [channel(0), channel(1), channel(2)];
}

/** Colours of every pixel in an RGBA block of `count` pixels. */
export function blockColors(data: ArrayLike<number>, count: number): Rgb[] {
  const colors: Rgb[] = [];
  for (let i = 0; i < count && i * 4 + 2 < data.length; i++) {
    colors.push([data[i * 4], data[i * 4 + 1], data[i * 4 + 2]]);
  }
  return colors;
}

/** One pixel of a frame buffer, or `null` outside it. */
export function pixelAt(frame: FrameBuffer, x: number, y: number): Rgb | null {
  if (x < 0 || y < 0 || x >= frame.width || y >= frame.height) return null;
  const i = (y * frame.width + x) * 4;
  return [frame.data[i], frame.data[i + 1], frame.data[i + 2]];
}

/** Median colour of the `size` square around `(x, y)` read from a frame buffer. */
export function sampleFromBuffer(frame: FrameBuffer, x: number, y: number, size: SampleSize): Rgb {
  const area = sampleArea(x, y, size, frame.width, frame.height);
  const colors: Rgb[] = [];
  for (let row = area.y; row < area.y + area.height; row++) {
    for (let col = area.x; col < area.x + area.width; col++) {
      const color = pixelAt(frame, col, row);
      if (color) colors.push(color);
    }
  }
  return medianColor(colors);
}

/** The loupe grid around `(cx, cy)`, row-major; `null` cells lie outside the frame. */
export function loupeCells(
  frame: FrameBuffer,
  cx: number,
  cy: number,
  radius = LOUPE_RADIUS,
): (Rgb | null)[] {
  const cells: (Rgb | null)[] = [];
  for (let dy = -radius; dy <= radius; dy++) {
    for (let dx = -radius; dx <= radius; dx++) cells.push(pixelAt(frame, cx + dx, cy + dy));
  }
  return cells;
}

/**
 * Paints `out` (RGBA, `rect.width × rect.height`) with `highlight` where the
 * frame pixel inside `rect` counts for `signal` (its colour model and outline
 * rule, exactly as the gate tests it), transparent elsewhere. Returns the
 * number of matching pixels.
 */
export function paintMatchMask(
  frame: FrameBuffer,
  rect: PixelRect,
  signal: SubtitleSignal,
  out: Uint8ClampedArray,
  highlight: readonly [number, number, number, number],
): number {
  const { color, outline } = compileSignal(signal);
  const { data, width: frameWidth } = frame;
  const [hr, hg, hb, ha] = highlight;
  let matched = 0;
  let lastKey = -1;
  let lastHit = false;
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
        lastHit = color(r, g, b);
      }
      if (lastHit && (!outline || outline(data, frameWidth, rect, col, row, r, g, b))) {
        out[d] = hr;
        out[d + 1] = hg;
        out[d + 2] = hb;
        out[d + 3] = ha;
        matched++;
      } else {
        out[d + 3] = 0;
      }
    }
  }
  return matched;
}

/** Integer pixel rectangle clamped inside the frame; `null` when empty. */
export function clampPixelRect(rect: PixelRect, width: number, height: number): PixelRect | null {
  const x = Math.max(0, Math.floor(rect.x));
  const y = Math.max(0, Math.floor(rect.y));
  const right = Math.min(width, Math.ceil(rect.x + rect.width));
  const bottom = Math.min(height, Math.ceil(rect.y + rect.height));
  if (right <= x || bottom <= y) return null;
  return { x, y, width: right - x, height: bottom - y };
}
