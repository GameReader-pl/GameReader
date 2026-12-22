import { expect, test } from "vitest";

import {
  formatRgb,
  parseRgb,
  rgbCss,
  sameRgb,
  SIGNAL_SWATCHES,
} from "#lib/components/preset-editor/signal-color.ts";

test("RGB helpers format as r/g/b and clamp out-of-range channels", () => {
  expect(formatRgb([255, 212, 0])).toBe("255/212/0");
  expect(formatRgb([300, -4, 18.6])).toBe("255/0/19");
  expect(rgbCss([255, 212, 0])).toBe("rgb(255 212 0)");
  expect(sameRgb([1, 2, 3], [1, 2, 3])).toBe(true);
  expect(sameRgb([1, 2, 3], [1, 2, 4])).toBe(false);
});

test("parseRgb accepts slash, comma and space separators", () => {
  expect(parseRgb("255/212/0")).toEqual([255, 212, 0]);
  expect(parseRgb(" 255 / 212 / 0 ")).toEqual([255, 212, 0]);
  expect(parseRgb("255, 212, 0")).toEqual([255, 212, 0]);
  expect(parseRgb("255 212\t0")).toEqual([255, 212, 0]);
});

test("parseRgb rejects malformed or out-of-range input instead of clamping", () => {
  for (const input of ["", "255/255", "255/255/255/0", "256/0/0", "-1/0/0", "#ffffff", "a/b/c"]) {
    expect(parseRgb(input)).toBeNull();
  }
  expect(parseRgb("1.5/0/0")).toBeNull();
});

test("every swatch is a valid RGB tuple with a unique label", () => {
  for (const swatch of SIGNAL_SWATCHES) {
    expect(parseRgb(formatRgb(swatch.rgb))).toEqual(swatch.rgb);
  }
  expect(new Set(SIGNAL_SWATCHES.map((swatch) => swatch.label)).size).toBe(SIGNAL_SWATCHES.length);
});
