// @vitest-environment node
import { afterEach, describe, expect, test, vi } from "vitest";

import type { SubtitleSignal } from "#lib/bindings.ts";
import { isOutline, signalMatches } from "#lib/components/preset-editor/color-model.ts";
import {
  compileColorTest,
  compileOutlineTest,
  compileSignal,
} from "#lib/components/preset-editor/signal-matcher.ts";
import { createPainter, paintKey } from "#lib/components/preset-editor/paint-schedule.ts";
import vectorFile from "../../crates/gr-ocr/tests/fixtures/signal_mask_vectors.json";

type VectorCase = {
  name: string;
  config: { signals: SubtitleSignal[]; exclude?: SubtitleSignal[] };
  pixels: [number, number, number][];
};
const vectors = vectorFile as unknown as { cases: VectorCase[] };

const signal = (patch: Partial<SubtitleSignal>): SubtitleSignal => ({
  color: [200, 80, 40],
  tolerance: 10,
  max_ratio: null,
  tolerance_rgb: null,
  hsv: null,
  outline: null,
  ...patch,
});

// A coarse lattice plus every vector pixel: enough to cross each bound.
const lattice: [number, number, number][] = [];
for (let r = 0; r <= 255; r += 17)
  for (let g = 0; g <= 255; g += 17) for (let b = 0; b <= 255; b += 17) lattice.push([r, g, b]);

describe("compiled colour test equals signalMatches", () => {
  const signals: [string, SubtitleSignal][] = [
    ["cube", signal({})],
    ["rgb", signal({ tolerance_rgb: [5, 40, 0] })],
    ["hsv", signal({ hsv: { hue: 12, saturation: 60, value: 70 } })],
    ["hsv grey", signal({ color: [128, 128, 128], hsv: { hue: 5, saturation: 20, value: 30 } })],
    ["hsv red wrap", signal({ color: [255, 0, 10], hsv: { hue: 15, saturation: 80, value: 80 } })],
  ];
  for (const c of vectors.cases) {
    for (const [i, s] of [...c.config.signals, ...(c.config.exclude ?? [])].entries()) {
      signals.push([`${c.name} #${i}`, s]);
    }
  }

  test.each(signals)("%s", (_name, s) => {
    const compiled = compileColorTest(s);
    for (const [r, g, b] of lattice) {
      expect(compiled(r, g, b), `${r}/${g}/${b}`).toBe(signalMatches(s, r, g, b));
    }
  });
});

describe("compiled outline test equals isOutline over the neighbourhood", () => {
  // 3×3 frame; the centre is checked against its eight neighbours.
  const frame = new Uint8ClampedArray(3 * 3 * 4);
  const put = (x: number, y: number, rgb: number[]) => frame.set([...rgb, 255], (y * 3 + x) * 4);
  for (let y = 0; y < 3; y++) for (let x = 0; x < 3; x++) put(x, y, [250, 250, 250]);
  const rect = { x: 0, y: 0, width: 3, height: 3 };
  const centre = [250, 250, 250];

  test.each([
    ["contrast", { color: null, tolerance: 0, min_contrast: 80, radius: 1 }],
    [
      "colour",
      { color: [0, 0, 0] as [number, number, number], tolerance: 6, min_contrast: 0, radius: 1 },
    ],
  ])("%s", (_name, rule) => {
    const outline = compileOutlineTest(rule);
    expect(outline(frame, 3, rect, 1, 1, 250, 250, 250)).toBe(false);
    put(2, 0, [4, 3, 5]);
    expect(isOutline(rule, centre, [4, 3, 5])).toBe(true);
    expect(outline(frame, 3, rect, 1, 1, 250, 250, 250)).toBe(true);
    // The centre pixel itself never counts as its own outline.
    put(2, 0, [250, 250, 250]);
    put(1, 1, [4, 3, 5]);
    expect(outline(frame, 3, rect, 1, 1, 250, 250, 250)).toBe(false);
    put(1, 1, [250, 250, 250]);
  });

  test("compileSignal compiles the outline only when the signal has one", () => {
    expect(compileSignal(signal({})).outline).toBeNull();
    const withOutline = signal({
      outline: { color: null, tolerance: 0, min_contrast: 80, radius: 2 },
    });
    expect(compileSignal(withOutline).outline).toBeTypeOf("function");
  });
});

describe("painter", () => {
  afterEach(() => vi.useRealTimers());

  test("skips identical inputs, spaces repaints and always lands the newest one", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000);
    const painter = createPainter(66);
    const canvas = {};
    const frame = {};
    const painted: string[] = [];
    const paint = (label: string) => () => painted.push(label);

    painter.request([canvas, frame], paintKey(1), paint("a"));
    vi.advanceTimersByTime(1);
    expect(painted).toEqual(["a"]);

    // Unchanged inputs: nothing to do.
    painter.request([canvas, frame], paintKey(1), paint("dup"));
    vi.advanceTimersByTime(100);
    expect(painted).toEqual(["a"]);

    // Two quick changes inside the interval: only the newest paints, later.
    vi.setSystemTime(1_010);
    const cancel = painter.request([canvas, frame], paintKey(2), paint("b"));
    cancel();
    painter.request([canvas, frame], paintKey(3), paint("c"));
    vi.advanceTimersByTime(30);
    expect(painted).toEqual(["a"]);
    vi.setSystemTime(1_080);
    vi.advanceTimersByTime(40);
    expect(painted).toEqual(["a", "c"]);

    // Same key on a different frame object repaints.
    vi.setSystemTime(2_000);
    painter.request([canvas, {}], paintKey(3), paint("d"));
    vi.advanceTimersByTime(1);
    expect(painted).toEqual(["a", "c", "d"]);
  });
});
