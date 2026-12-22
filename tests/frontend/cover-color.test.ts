import { expect, test } from "vitest";
import { dominantColor } from "#lib/utils/cover-color.ts";

function pixels(...colors: [number, number, number, number][]): Uint8ClampedArray {
  return new Uint8ClampedArray(colors.flat());
}

test("a vivid subject outweighs large black and white areas", () => {
  const rgb = dominantColor(
    pixels(
      [0, 0, 0, 255],
      [0, 0, 0, 255],
      [255, 255, 255, 255],
      [255, 255, 255, 255],
      [200, 40, 40, 255],
    ),
  );
  expect(rgb).not.toBeNull();
  expect(rgb!.r).toBeGreaterThan(rgb!.g * 2);
  expect(rgb!.r).toBeGreaterThan(rgb!.b * 2);
});

test("the tint is lifted out of near-black and transparent pixels are ignored", () => {
  const rgb = dominantColor(pixels([20, 10, 40, 255], [255, 0, 0, 0]));
  expect(Math.max(rgb!.r, rgb!.g, rgb!.b)).toBeGreaterThanOrEqual(140);
  expect(rgb!.b).toBeGreaterThan(rgb!.r);
});

test("an image with no opaque pixels has no colour", () => {
  expect(dominantColor(pixels([255, 0, 0, 0]))).toBeNull();
});
