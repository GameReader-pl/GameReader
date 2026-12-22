import { expect, test } from "vitest";
import * as g from "#lib/components/preset-editor/roi-geometry.ts";

test("contain fitting letterboxes both orientations and rejects missing dimensions", () => {
  expect(g.fitContain(100, 100, 200, 100)).toEqual({ left: 0, top: 25, width: 100, height: 50 });
  expect(g.fitContain(100, 100, 100, 200)).toEqual({ left: 25, top: 0, width: 50, height: 100 });
  for (let index = 0; index < 4; index++) {
    const dimensions: [number, number, number, number] = [100, 100, 100, 100];
    dimensions[index] = 0;
    expect(g.fitContain(...dimensions)).toBeNull();
  }
});

test("stretch mapping normalizes reversed and out-of-bounds rectangles", () => {
  expect(
    g.mapSpecToFramePx(
      { x: 0.8, y: 0.8, width: -0.6, height: -0.6 },
      g.stretchGeometry(),
      100,
      100,
    ),
  ).toEqual({ x: 20, y: 20, width: 60, height: 60 });
  expect(
    g.mapSpecToFramePx({ x: -1, y: -1, width: 3, height: 3 }, g.stretchGeometry(), 100, 100),
  ).toEqual({ x: 0, y: 0, width: 100, height: 100 });
  expect(
    g.mapSpecToFramePx({ x: null, y: null, width: null, height: null }, g.stretchGeometry(), 0, 0),
  ).toEqual({ x: 0, y: 0, width: 0, height: 0 });
});

test.each(g.ANCHOR_GRID.flat())(
  "anchor %s keeps the reference offset across a wider frame",
  (anchor) => {
    const [ax, ay] = g.ANCHOR_UNIT[anchor];
    const geometry = g.anchoredGeometry({ width: 100, height: 100 }, anchor);
    expect(g.isAnchored(geometry)).toBe(true);
    expect(
      g.mapSpecToFramePx({ x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, geometry, 200, 100),
    ).toEqual({ x: ax * 100 + 20, y: 20, width: 20, height: 20 });
    expect(g.inferAnchor({ x: ax * 0.8, y: ay * 0.8, width: 0.1, height: 0.1 })).toBe(anchor);
  },
);

test("inferred geometry, invalid references and normalized mapping use safe fallbacks", () => {
  const rect = { x: 0.4, y: 0.8, width: 0.2, height: 0.1 };
  expect(
    g.mapSpecToFramePx(rect, g.anchoredGeometry({ width: 100, height: 100 }), 200, 100),
  ).toEqual({ x: 90, y: 80, width: 20, height: 10 });
  for (const reference of [
    { width: 0, height: 100 },
    { width: 100, height: 0 },
  ]) {
    expect(g.mapSpecToFramePx(rect, g.anchoredGeometry(reference), 200, 100)).toEqual({
      x: 80,
      y: 80,
      width: 40,
      height: 10,
    });
  }
  expect(g.mapSpecToFrameNormalized(rect, g.stretchGeometry(), 100, 100)).toEqual(rect);
  expect(g.mapSpecToFrameNormalized(rect, g.stretchGeometry(), 0, 100)).toEqual({
    x: 0,
    y: 0,
    width: 0,
    height: 0,
  });
});

test("screen coordinates, corners and scaled client coordinates map into the fitted image", () => {
  const fit = { left: 10, top: 20, width: 100, height: 200 };
  const rect = { x: 0.1, y: 0.2, width: 0.3, height: 0.4 };
  expect(g.roiToScreen(rect, fit)).toEqual({ left: 20, top: 60, width: 30, height: 80 });
  for (const [corner, left, top] of [
    ["tl", 20, 60],
    ["tr", 50, 60],
    ["bl", 20, 140],
    ["br", 50, 140],
  ] as const) {
    const mapped = g.cornerToScreen(corner, rect, fit);
    expect(mapped.left).toBeCloseTo(left);
    expect(mapped.top).toBeCloseTo(top);
  }
  const missing = { x: null, y: null, width: null, height: null };
  expect(g.roiToScreen(missing, fit)).toEqual({ left: 10, top: 20, width: 0, height: 0 });
  expect(g.cornerToScreen("br", missing, fit)).toEqual({ left: 10, top: 20 });
  expect(g.clampRect(missing)).toEqual({ x: 0, y: 0, width: 0, height: 0 });
  expect(g.clampRect({ x: -1, y: 2, width: Infinity, height: NaN })).toEqual({
    x: 0,
    y: 1,
    width: 0,
    height: 0,
  });
  expect(g.pixelToNormalized(50, 100, fit)).toEqual({ x: 0.5, y: 0.5 });
  expect(g.canvasClientToImagePx(65, 125, new DOMRect(0, 0, 110, 210), 100, 200, fit)).toEqual({
    x: 50,
    y: 100,
  });
  expect(g.canvasClientToImagePx(0, 0, new DOMRect(), 100, 200, fit)).toBeNull();
});

// Shared with gr-core's tests/roi_geometry_vectors.rs: the canvas and the
// screenshot test must project an area exactly as the runtime captures it.
import geometryVectors from "../../crates/gr-core/tests/fixtures/roi_geometry_vectors.json";
import type { RoiGeometry } from "#lib/bindings.ts";

type GeometryCase = {
  name: string;
  rect: { x: number; y: number; width: number; height: number };
  geometry: RoiGeometry;
  target: [number, number];
  expected: [number, number, number, number];
};

test.each((geometryVectors as unknown as { cases: GeometryCase[] }).cases)(
  "projection vector: $name",
  ({ rect, geometry, target, expected }) => {
    const px = g.mapSpecToFramePx(rect, geometry, target[0], target[1]);
    expect([px.x, px.y, px.width, px.height]).toEqual(expected);
  },
);

test("ui_scale is carried as stored: unset stays absent, set values survive", () => {
  const reference = { width: 1920, height: 1080 };
  expect(g.anchoredGeometry(reference)).not.toHaveProperty("ui_scale");
  expect(g.anchoredGeometry(reference, undefined, null)).not.toHaveProperty("ui_scale");
  expect(g.anchoredGeometry(reference, "center", "fixed")).toEqual({
    mode: "anchored",
    reference,
    anchor: "center",
    ui_scale: "fixed",
  });
  expect(g.anchoredGeometry(reference, undefined, "with_resolution")).toHaveProperty(
    "ui_scale",
    "with_resolution",
  );
  expect(g.uiScaleOf(g.anchoredGeometry(reference))).toBe("with_resolution");
  expect(g.uiScaleOf(g.anchoredGeometry(reference, undefined, "fixed"))).toBe("fixed");
  expect(g.uiScaleOf(g.stretchGeometry())).toBe("with_resolution");
  expect(g.storedUiScale(g.stretchGeometry())).toBeUndefined();
});
