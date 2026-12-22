import { expect, test } from "vitest";

import { legacyTolerance, signalMatches } from "#lib/components/preset-editor/color-model.ts";
import {
  DEFAULT_HSV_TOLERANCE,
  fitPoints,
  hsvTargetIsGrey,
  withColorModel,
  withLegacyTolerance,
  withSample,
} from "#lib/components/preset-editor/signal-fit.ts";
import type { Rgb } from "#lib/components/preset-editor/signal-color.ts";
import type { SubtitleSignal } from "#lib/bindings.ts";

const WHITE_POINTS: Rgb[] = [
  [250, 248, 240],
  [255, 255, 255],
  [244, 246, 250],
];

const RED_POINTS: Rgb[] = [
  [204, 73, 47],
  [150, 52, 34],
  [230, 90, 60],
];

test("a single point carries no fit, so the signal keeps its tolerance", () => {
  expect(fitPoints([[200, 10, 10]], "rgb")).toEqual({ color: [200, 10, 10], fit: null });
});

test("the shared-tolerance fit covers every point with a margin of 2", () => {
  const { color, fit } = fitPoints(WHITE_POINTS, "cube");
  expect(color).toEqual([250, 248, 250]);
  // Largest deviation is |240-250| = 10, plus the margin.
  expect(fit).toEqual({ tolerance: 12 });
  const signal = withSample({ color: [0, 0, 0], tolerance: 1 }, color, fit);
  for (const point of WHITE_POINTS) expect(signalMatches(signal, ...point)).toBe(true);
});

test("the R/G/B fit is per channel and its legacy tolerance is the widest", () => {
  const { color, fit } = fitPoints(WHITE_POINTS, "rgb");
  expect(fit).toEqual({ tolerance: 12, tolerance_rgb: [8, 9, 12] });
  const signal = withSample(
    { color: [0, 0, 0], tolerance: 1, tolerance_rgb: [1, 1, 1] },
    color,
    fit,
  );
  for (const point of WHITE_POINTS) expect(signalMatches(signal, ...point)).toBe(true);
  expect(signal.tolerance).toBe(12);
});

test("the HSV fit matches a darker and a brighter shade of the same red", () => {
  const { color, fit } = fitPoints(RED_POINTS, "hsv");
  const signal = withSample(
    { color: [0, 0, 0], tolerance: 0, hsv: DEFAULT_HSV_TOLERANCE },
    color,
    fit,
  );
  for (const point of RED_POINTS) expect(signalMatches(signal, ...point)).toBe(true);
  // A green of the same brightness stays out.
  expect(signalMatches(signal, 60, 204, 47)).toBe(false);
  expect(signal.tolerance).toBe(legacyTolerance(signal));
});

test("a single-pixel sample keeps the model and refreshes the legacy tolerance", () => {
  const signal: SubtitleSignal = {
    color: [255, 255, 255],
    tolerance: 0,
    hsv: { hue: 10, saturation: 40, value: 30 },
  };
  const next = withSample(signal, [204, 73, 47], null);
  expect(next.hsv).toEqual(signal.hsv);
  expect(next.tolerance).toBe(legacyTolerance(next));
  expect(next.tolerance).toBeGreaterThan(30);
});

test("switching models seeds the new model and never narrows the legacy tolerance", () => {
  const cube: SubtitleSignal = { color: [204, 73, 47], tolerance: 10 };
  const rgb = withColorModel(cube, "rgb");
  expect(rgb).toEqual({ color: [204, 73, 47], tolerance: 10, tolerance_rgb: [10, 10, 10] });
  const hsv = withColorModel(rgb, "hsv");
  expect(hsv.tolerance_rgb).toBeUndefined();
  expect(hsv.hsv).toEqual(DEFAULT_HSV_TOLERANCE);
  expect(hsv.tolerance).toBe(legacyTolerance(hsv));
  const back = withColorModel(hsv, "cube");
  expect(back.hsv).toBeUndefined();
  expect(back.tolerance).toBe(hsv.tolerance);
  expect(withColorModel({ ...cube, hsv: { hue: 5, saturation: 5, value: 5 } }, "hsv").hsv).toEqual({
    hue: 5,
    saturation: 5,
    value: 5,
  });
});

test("the legacy tolerance follows R/G/B edits but leaves the cube alone", () => {
  const cube: SubtitleSignal = { color: [1, 2, 3], tolerance: 7 };
  expect(withLegacyTolerance(cube)).toBe(cube);
  expect(withLegacyTolerance({ ...cube, tolerance_rgb: [3, 20, 4] }).tolerance).toBe(20);
});

test("grey and white targets are flagged as a poor fit for HSV", () => {
  expect(hsvTargetIsGrey({ color: [255, 255, 255], tolerance: 0 })).toBe(true);
  expect(hsvTargetIsGrey({ color: [204, 73, 47], tolerance: 0 })).toBe(false);
});
