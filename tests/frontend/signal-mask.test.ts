// @vitest-environment node
import { describe, expect, test } from "vitest";

import type { SignalGateVerdict, SubtitleDetectionConfig } from "#lib/bindings.ts";
import {
  ceilingPixels,
  EXCLUDED_MASK_COLOR,
  evaluatePixels,
  floorPixels,
  paintSignalMask,
  SIGNAL_MASK_PALETTE,
} from "#lib/components/preset-editor/signal-mask.ts";
import type { FrameBuffer } from "#lib/components/preset-editor/pixel-sampling.ts";
import vectorFile from "../../crates/gr-ocr/tests/fixtures/signal_mask_vectors.json";

type VectorCase = {
  name: string;
  width?: number;
  config: SubtitleDetectionConfig;
  pixels: [number, number, number][];
  expected: {
    per_signal: number[];
    union: number;
    variants?: number[][];
    excluded: number;
    floor: number;
    ceilings: (number | null)[];
    verdict: SignalGateVerdict;
  };
};

// The same file `crates/gr-ocr/tests/signal_mask_vectors.rs` runs against
// the Rust gate, so the editor's mask cannot drift from what the game sees.
const vectors = vectorFile as unknown as { cases: VectorCase[] };

describe("shared signal mask vectors", () => {
  test("hold cases", () => {
    expect(vectors.cases.length).toBeGreaterThan(5);
  });

  test.each(vectors.cases.map((c) => [c.name, c] as const))("%s", (_name, c) => {
    const { variants, ...result } = evaluatePixels(c.config, c.pixels, c.width);
    if (c.expected.variants !== undefined) {
      expect(variants.map((terms) => terms.map((t) => t.count))).toEqual(c.expected.variants);
    }
    expect(result).toEqual({
      perSignal: c.expected.per_signal,
      union: c.expected.union,
      excluded: c.expected.excluded,
      total: c.pixels.length,
      floor: c.expected.floor,
      ceilings: c.expected.ceilings,
      verdict: c.expected.verdict,
    });
  });
});

const white = { color: [255, 255, 255] as [number, number, number], tolerance: 0 };

test("floor and ceiling round like Rust's f32 shares", () => {
  const cfg: SubtitleDetectionConfig = {
    signals: [white],
    combinator: "any",
    min_signal_pixels: 40,
  };
  expect(floorPixels(cfg, 10_000)).toBe(40);
  expect(floorPixels({ ...cfg, min_ratio: 0.1 }, 10)).toBe(2);
  expect(floorPixels({ ...cfg, min_ratio: 2 }, 10)).toBe(10);
  expect(ceilingPixels(white, 10)).toBeNull();
  expect(ceilingPixels({ ...white, max_ratio: 0.5 }, 11)).toBe(5);
});

test("paints signals in palette order, excluded pixels grey, the rest transparent", () => {
  const pixels: [number, number, number][] = [
    [255, 255, 255],
    [0, 0, 0],
    [128, 128, 128],
    [10, 200, 10],
  ];
  const data = new Uint8ClampedArray(pixels.length * 4 * 2);
  // Row 0 is outside the rect; only row 1 is painted.
  pixels.forEach((rgb, i) => data.set([...rgb, 255], (pixels.length + i) * 4));
  const frame: FrameBuffer = { data, width: pixels.length, height: 2 };
  const cfg: SubtitleDetectionConfig = {
    signals: [white, { color: [0, 0, 0], tolerance: 0 }],
    combinator: "any",
    min_signal_pixels: 3,
    exclude: [{ color: [128, 128, 128], tolerance: 0 }],
  };
  const out = new Uint8ClampedArray(pixels.length * 4).fill(9);
  const result = paintSignalMask(cfg, frame, { x: 0, y: 1, width: 4, height: 1 }, out);

  expect([...out.slice(0, 4)]).toEqual([...SIGNAL_MASK_PALETTE[0]]);
  expect([...out.slice(4, 8)]).toEqual([...SIGNAL_MASK_PALETTE[1]]);
  expect([...out.slice(8, 12)]).toEqual([...EXCLUDED_MASK_COLOR]);
  expect(out[15]).toBe(0);
  expect(result).toMatchObject({ perSignal: [1, 1], union: 2, excluded: 1, total: 4 });
  expect(result.verdict).toEqual({ kind: "below_floor" });
});

test("palette wraps for more signals than colours", () => {
  const signals = Array.from({ length: SIGNAL_MASK_PALETTE.length + 1 }, (_, i) => ({
    color: [i, i, i] as [number, number, number],
    tolerance: 0,
  }));
  const last = SIGNAL_MASK_PALETTE.length;
  const data = new Uint8ClampedArray([last, last, last, 255]);
  const out = new Uint8ClampedArray(4);
  paintSignalMask(
    { signals, combinator: "any", min_signal_pixels: 0 },
    { data, width: 1, height: 1 },
    { x: 0, y: 0, width: 1, height: 1 },
    out,
  );
  expect([...out]).toEqual([...SIGNAL_MASK_PALETTE[0]]);
});
