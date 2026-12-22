// @vitest-environment node
import { describe, expect, test } from "vitest";

import {
  EXACT_PX_LIMIT,
  ceilingPxFromShare,
  ceilingShareFromPx,
  floorPxFromShare,
  floorShareFromPx,
  heightMaxPxFromShare,
  heightMaxShareFromPx,
  heightMinPxFromShare,
  heightMinShareFromPx,
  pxFromShare,
  roiPixelSize,
} from "#lib/components/preset-editor/pixel-share.ts";
import { anchoredGeometry, stretchGeometry } from "#lib/components/preset-editor/roi-geometry.ts";
import type { RoiPreset } from "#lib/bindings.ts";
import vectorFile from "../../crates/gr-ocr/tests/fixtures/pixel_share_vectors.json";

type Kind = "floor" | "ceiling" | "height_min" | "height_max";
type VectorCase = {
  name: string;
  kind: Kind;
  size: number;
  typed: number;
  share: number;
  px: number;
};

const cases = (vectorFile as { cases: VectorCase[] }).cases;

describe("shared pixel ↔ share vectors (read by gr-ocr's pixel_share_vectors.rs too)", () => {
  test("the file covers every kind across many sizes", () => {
    expect(cases.length).toBeGreaterThan(100);
    expect(new Set(cases.map((c) => c.kind))).toEqual(
      new Set(["floor", "ceiling", "height_min", "height_max"]),
    );
  });

  test.each(cases)("$name: the editor writes the golden share and shows its pixels", (c) => {
    const codecs = {
      floor: [floorShareFromPx, floorPxFromShare],
      ceiling: [ceilingShareFromPx, ceilingPxFromShare],
      height_min: [heightMinShareFromPx, heightMinPxFromShare],
      height_max: [heightMaxShareFromPx, heightMaxPxFromShare],
    } as const;
    const [encode, decode] = codecs[c.kind];
    expect(encode(c.typed, c.size)).toBe(c.share);
    expect(decode(c.share, c.size)).toBe(c.px);
    if (c.typed < EXACT_PX_LIMIT) expect(c.px).toBe(c.typed);
  });
});

describe("round trip on the screenshot the author typed on", () => {
  // The editor must show back exactly what was typed. The f32 rounding error
  // grows with the pixel count, so the risky ROIs are the smallest (half a
  // pixel is a large share) and the largest up to 4K (the error is biggest).
  // Both bands are swept at every count; the golden vectors above cover the
  // sizes between. A full 1…2160 sweep is ~2.3M pairs: fine in a plain
  // worker, but CI's `vmThreads` pool makes every `Math` lookup a VM-context
  // global access and the sweep takes most of a minute.
  const sizes = [
    ...Array.from({ length: 256 }, (_, i) => i + 1),
    ...Array.from({ length: 64 }, (_, i) => 2160 - i),
  ];

  test("every height and every count round-trips exactly", () => {
    const misses: string[] = [];
    for (const size of sizes) {
      for (let px = 0; px <= size; px += 1) {
        if (floorPxFromShare(floorShareFromPx(px, size), size) !== px)
          misses.push(`min ${px}/${size}`);
        if (ceilingPxFromShare(ceilingShareFromPx(px, size), size) !== px) {
          misses.push(`max ${px}/${size}`);
        }
        if (heightMinPxFromShare(heightMinShareFromPx(px, size), size) !== px) {
          misses.push(`height min ${px}/${size}`);
        }
        if (heightMaxPxFromShare(heightMaxShareFromPx(px, size), size) !== px) {
          misses.push(`height max ${px}/${size}`);
        }
        if (misses.length > 5) break;
      }
    }
    expect(misses).toEqual([]);
  });

  test("height decoding follows the gate's comparison, not a rounded product", () => {
    // f32(0.16) × 150 is 23.99…, but the gate keeps a 24-px line because
    // f32(24 / 150) equals f32(0.16).
    expect(ceilingPxFromShare(0.16, 150)).toBe(23);
    expect(heightMaxPxFromShare(0.16, 150)).toBe(24);
    expect(Math.fround(24 / 150) <= Math.fround(0.16)).toBe(true);
    // Every stored share decodes to the exact boundary the gate applies.
    for (const share of [0, 0.063, 0.1, 0.16, 0.333, 0.5, 0.999, 1]) {
      for (const size of [7, 150, 200, 1080]) {
        const min = heightMinPxFromShare(share, size);
        const max = heightMaxPxFromShare(share, size);
        const kept = (h: number, test: (r: number) => boolean) => test(Math.fround(h / size));
        expect(kept(min, (r) => r >= Math.fround(share))).toBe(true);
        if (min > 0) expect(kept(min - 1, (r) => r >= Math.fround(share))).toBe(false);
        expect(kept(max, (r) => r <= Math.fround(share))).toBe(true);
        if (max < size) expect(kept(max + 1, (r) => r <= Math.fround(share))).toBe(false);
      }
    }
  });

  test("area counts round-trip on common ROI sizes, densely at small counts", () => {
    const areas = [776 * 150, 1166 * 225, 1600 * 200, 1555 * 300, 2333 * 450, 3840 * 2160];
    for (const area of areas) {
      const step = Math.max(1, Math.floor(area / 5000));
      const counts = [
        ...Array.from({ length: 1000 }, (_, i) => i),
        ...Array.from({ length: Math.floor(area / step) + 1 }, (_, i) => i * step),
        area - 1,
        area,
      ];
      for (const px of counts) {
        expect(floorPxFromShare(floorShareFromPx(px, area), area)).toBe(px);
        expect(ceilingPxFromShare(ceilingShareFromPx(px, area), area)).toBe(px);
      }
    }
  });

  test("negative control: storing N / size without the midpoint loses pixels", () => {
    // Proves the sweep above can tell a correct encoding from a naive one.
    let naiveMisses = 0;
    for (let size = 1; size <= 2160 && naiveMisses === 0; size += 1) {
      for (let px = 1; px <= size; px += 1) {
        if (floorPxFromShare(px / size, size) !== px) naiveMisses += 1;
        if (ceilingPxFromShare(px / size, size) !== px) naiveMisses += 1;
      }
    }
    expect(
      naiveMisses,
      "the naive encoding never failed; the control lost its meaning",
    ).toBeGreaterThan(0);
  });

  test("ordering survives: a floor and a ceiling of the same count keep min ≤ max", () => {
    for (const size of [150, 225, 1080]) {
      for (let px = 0; px <= size; px += 7) {
        expect(floorShareFromPx(px, size)).toBeLessThan(ceilingShareFromPx(px, size));
      }
    }
  });

  test("typed values are clamped to the ROI and rounded to whole pixels", () => {
    expect(floorPxFromShare(floorShareFromPx(-5, 200), 200)).toBe(0);
    expect(floorPxFromShare(floorShareFromPx(999, 200), 200)).toBe(200);
    expect(ceilingPxFromShare(ceilingShareFromPx(999, 200), 200)).toBe(200);
    expect(floorPxFromShare(floorShareFromPx(19.6, 200), 200)).toBe(20);
    expect(floorShareFromPx(0, 200)).toBe(0);
    expect(ceilingShareFromPx(200, 200)).toBe(1);
  });

  test("decoding mirrors gr_core::ratio_of, including the f32 cast and clamping", () => {
    expect(pxFromShare(0.0025, 1000, "up")).toBe(3);
    expect(pxFromShare(0.0025, 1000, "down")).toBe(2);
    expect(pxFromShare(2, 100, "down")).toBe(100);
    expect(pxFromShare(-1, 100, "up")).toBe(0);
  });

  test("above 2^22 the nearest expressible count is kept and shown", () => {
    const area = 7680 * 4320;
    const share = ceilingShareFromPx(area - 1, area);
    expect(Math.abs(ceilingPxFromShare(share, area) - (area - 1))).toBeLessThanOrEqual(2);
  });
});

describe("roiPixelSize", () => {
  const roi = (geometry: RoiPreset["geometry"]): RoiPreset =>
    ({
      name: "r",
      rect: { x: 0.25, y: 0.8, width: 0.5, height: 0.1 },
      geometry,
      preprocessing: [],
      signal_detection: null,
      center_line_filter: null,
      strip_speaker_prefix: false,
      speaker_label: null,
    }) as RoiPreset;

  test("measures the crop on the screenshot being viewed", () => {
    expect(roiPixelSize(roi(stretchGeometry()), { width: 1920, height: 1080 })).toEqual({
      width: 960,
      height: 108,
      area: 960 * 108,
      frame: { width: 1920, height: 1080 },
      scaling: "stretch",
    });
  });

  test("says how the crop follows another resolution", () => {
    const frame = { width: 1920, height: 1080 };
    const reference = { width: 1920, height: 1080 };
    expect(roiPixelSize(roi(anchoredGeometry(reference)), frame)?.scaling).toBe("with_resolution");
    expect(roiPixelSize(roi(anchoredGeometry(reference, undefined, "fixed")), frame)?.scaling).toBe(
      "fixed",
    );
  });

  test("falls back to the anchored reference without a screenshot", () => {
    const size = roiPixelSize(roi(anchoredGeometry({ width: 2560, height: 1440 })), null);
    expect(size?.frame).toEqual({ width: 2560, height: 1440 });
    expect(size?.height).toBe(144);
  });

  test("is unknown without a screenshot or an anchored reference", () => {
    expect(roiPixelSize(roi(stretchGeometry()), null)).toBeNull();
  });
});
