import { expect, test } from "vitest";

import {
  blockColors,
  clampPixelRect,
  loupeCells,
  medianColor,
  paintMatchMask,
  sampleArea,
  sampleFromBuffer,
  type FrameBuffer,
} from "#lib/components/preset-editor/pixel-sampling.ts";
import type { Rgb } from "#lib/components/preset-editor/signal-color.ts";

/** `width × height` frame filled with `fill`, with optional per-pixel overrides. */
function frameOf(
  width: number,
  height: number,
  fill: Rgb,
  overrides: Record<string, Rgb> = {},
): FrameBuffer {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const color = overrides[`${x},${y}`] ?? fill;
      const i = (y * width + x) * 4;
      data.set([...color, 255], i);
    }
  }
  return { data, width, height };
}

test("sample areas are centred and clamped to the frame", () => {
  expect(sampleArea(5, 5, 1, 10, 10)).toEqual({ x: 5, y: 5, width: 1, height: 1 });
  expect(sampleArea(5, 5, 3, 10, 10)).toEqual({ x: 4, y: 4, width: 3, height: 3 });
  expect(sampleArea(0, 9, 5, 10, 10)).toEqual({ x: 0, y: 7, width: 3, height: 3 });
});

test("median colour is per channel and ignores a single outlier", () => {
  expect(
    medianColor([
      [250, 250, 250],
      [255, 255, 255],
      [0, 0, 0],
      [252, 251, 253],
      [254, 254, 254],
    ]),
  ).toEqual([252, 251, 253]);
  expect(blockColors([1, 2, 3, 255, 4, 5, 6, 255], 2)).toEqual([
    [1, 2, 3],
    [4, 5, 6],
  ]);
});

test("a 3x3 buffer sample on an anti-aliased stroke edge keeps the stroke colour", () => {
  const frame = frameOf(5, 5, [250, 250, 250], { "2,2": [90, 90, 90], "1,1": [10, 10, 10] });
  expect(sampleFromBuffer(frame, 2, 2, 1)).toEqual([90, 90, 90]);
  expect(sampleFromBuffer(frame, 2, 2, 3)).toEqual([250, 250, 250]);
});

test("the loupe grid marks pixels outside the frame", () => {
  const frame = frameOf(3, 3, [1, 2, 3]);
  const cells = loupeCells(frame, 0, 0, 1);
  expect(cells).toHaveLength(9);
  expect(cells[0]).toBeNull();
  expect(cells[4]).toEqual([1, 2, 3]);
  expect(cells[8]).toEqual([1, 2, 3]);
});

test("match mask paints only matching pixels inside the ROI", () => {
  const frame = frameOf(4, 3, [0, 0, 0], {
    "1,1": [255, 255, 255],
    "2,1": [250, 250, 250],
    "3,0": [255, 255, 255],
  });
  const rect = { x: 1, y: 1, width: 2, height: 2 };
  const out = new Uint8ClampedArray(rect.width * rect.height * 4).fill(9);
  const matched = paintMatchMask(
    frame,
    rect,
    { color: [255, 255, 255], tolerance: 5 },
    out,
    [255, 0, 255, 170],
  );
  expect(matched).toBe(2);
  expect(Array.from(out.slice(0, 8))).toEqual([255, 0, 255, 170, 255, 0, 255, 170]);
  expect(out[11]).toBe(0);
  expect(out[15]).toBe(0);
});

test("pixel rects are clamped to integers inside the frame", () => {
  expect(clampPixelRect({ x: -2.5, y: 1.2, width: 5, height: 3.4 }, 4, 4)).toEqual({
    x: 0,
    y: 1,
    width: 3,
    height: 3,
  });
  expect(clampPixelRect({ x: 5, y: 0, width: 2, height: 2 }, 4, 4)).toBeNull();
});

test("the match mask applies the signal's outline rule, not only its colour", () => {
  // A white 2x1 stroke on black: both stroke pixels have a dark neighbour.
  const frame = frameOf(4, 3, [0, 0, 0], { "1,1": [255, 255, 255], "2,1": [255, 255, 255] });
  const rect = { x: 0, y: 0, width: 4, height: 3 };
  const out = new Uint8ClampedArray(4 * 3 * 4);
  const outlined = { color: [255, 255, 255] as Rgb, tolerance: 0 };
  expect(
    paintMatchMask(
      frame,
      rect,
      { ...outlined, outline: { color: null, tolerance: 0, min_contrast: 100, radius: 1 } },
      out,
      [255, 0, 255, 170],
    ),
  ).toBe(2);
  // A flat white patch has no contrasting neighbour, so nothing matches.
  const flat = frameOf(3, 3, [255, 255, 255]);
  expect(
    paintMatchMask(
      flat,
      { x: 0, y: 0, width: 3, height: 3 },
      { ...outlined, outline: { color: null, tolerance: 0, min_contrast: 100, radius: 1 } },
      new Uint8ClampedArray(36),
      [255, 0, 255, 170],
    ),
  ).toBe(0);
});
