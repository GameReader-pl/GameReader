// @vitest-environment node
import { expect, test } from "vitest";

import type { RoiPreset, SignalDiagnostics, SubtitleDetectionConfig } from "#lib/bindings.ts";
import {
  copySignalDetection,
  formatShare,
  parsePercent,
  roiReferenceArea,
  signalDetectionError,
  withLegacyFloor,
} from "#lib/components/preset-editor/signal-detection-model.ts";
import { countWithShare, rejectReason } from "#lib/components/preset-editor/signal-verdict.ts";
import { anchoredGeometry, stretchGeometry } from "#lib/components/preset-editor/roi-geometry.ts";

const legacy: SubtitleDetectionConfig = {
  signals: [{ color: [255, 255, 255], tolerance: 5 }],
  combinator: "all",
  min_signal_pixels: 50,
};

function roiWith(cfg: SubtitleDetectionConfig | null, anchored = false): RoiPreset {
  return {
    name: "subs",
    rect: { x: 0, y: 0.5, width: 0.5, height: 0.25 },
    geometry: anchored
      ? anchoredGeometry({ width: 2000, height: 1000 }, "bottom_center")
      : stretchGeometry(),
    preprocessing: [],
    signal_detection: cfg,
  };
}

test("a legacy config copies to exactly its original shape", () => {
  const copy = copySignalDetection(legacy);
  expect(JSON.stringify(copy)).toBe(JSON.stringify(legacy));
  expect(copy?.signals?.[0]).not.toBe(legacy.signals?.[0]);
  expect(copySignalDetection(null)).toBeNull();
  expect(copySignalDetection(undefined)).toBeNull();
});

test("new fields survive the copy", () => {
  const cfg: SubtitleDetectionConfig = {
    ...legacy,
    min_ratio: 0.01,
    signals: [{ color: [1, 2, 3], tolerance: 4, max_ratio: 0.2 }],
    exclude: [{ color: [9, 9, 9], tolerance: 1 }],
  };
  expect(copySignalDetection(cfg)).toEqual(cfg);
  expect(copySignalDetection({ ...legacy, exclude: [], min_ratio: null })).toEqual(legacy);
});

test("validation mirrors SubtitleDetectionConfig::validate", () => {
  expect(signalDetectionError(null)).toBeNull();
  expect(signalDetectionError(legacy)).toBeNull();
  expect(signalDetectionError({ ...legacy, min_ratio: 1.5 })).toMatch(/0–100%/);
  expect(signalDetectionError({ ...legacy, min_ratio: Number.NaN })).toMatch(/0–100%/);
  const capped = (max_ratio: number) => ({
    ...legacy,
    signals: [{ color: [0, 0, 0] as [number, number, number], tolerance: 0, max_ratio }],
  });
  expect(signalDetectionError(capped(0))).toMatch(/większy od 0%/);
  expect(signalDetectionError(capped(1))).toBeNull();
  expect(
    signalDetectionError({
      ...legacy,
      exclude: [{ color: [0, 0, 0], tolerance: 0, max_ratio: 2 }],
    }),
  ).toMatch(/większy od 0%/);
  expect(signalDetectionError({ ...capped(0.01), min_ratio: 0.02 })).toMatch(/kolor 1 ma maksimum/);
  expect(signalDetectionError({ ...capped(0.01), min_ratio: 0.02, combinator: "any" })).toBeNull();
});

test("the reference area comes from the anchor, else the frame", () => {
  expect(roiReferenceArea(roiWith(legacy, true), { width: 10, height: 10 })).toBe(1000 * 250);
  expect(roiReferenceArea(roiWith(legacy), { width: 400, height: 200 })).toBe(200 * 50);
  expect(roiReferenceArea(roiWith(legacy), null)).toBeNull();
  expect(roiReferenceArea(roiWith(legacy), { width: 0, height: 200 })).toBeNull();
});

test("a ratio floor keeps min_signal_pixels in step for older apps", () => {
  const frame = { width: 400, height: 200 };
  expect(withLegacyFloor(roiWith(legacy), frame).signal_detection).toBe(legacy);
  const ratio = roiWith({ ...legacy, min_ratio: 0.01 });
  expect(withLegacyFloor(ratio, frame).signal_detection?.min_signal_pixels).toBe(100);
  expect(withLegacyFloor(ratio, null)).toBe(ratio);
  const inStep = roiWith({ ...legacy, min_ratio: 0.01, min_signal_pixels: 100 });
  expect(withLegacyFloor(inStep, frame)).toBe(inStep);
  expect(withLegacyFloor(roiWith(null), frame).signal_detection).toBeNull();
});

test("percent helpers use the Polish decimal comma", () => {
  expect(formatShare(0.0125)).toBe("1,25%");
  expect(formatShare(0.5, 0)).toBe("50%");
  expect(parsePercent("1,5")).toBeCloseTo(0.015);
  expect(parsePercent(" 30 ")).toBeCloseTo(0.3);
  expect(parsePercent("")).toBeNull();
  expect(parsePercent("abc")).toBeNull();
});

const diagnostics = (verdict: SignalDiagnostics["verdict"]): SignalDiagnostics => ({
  union: 30,
  variants: [],
  excluded: 0,
  total: 1000,
  floor: 50,
  ceilings: [null, 40],
  verdict,
});

test("reject reasons name the floor, the weak signal or the crossed ceiling", () => {
  expect(rejectReason(diagnostics({ kind: "pass" }), [30, 30], { combinator: "any" })).toBeNull();
  expect(rejectReason(diagnostics({ kind: "below_floor" }), [30, 5], { combinator: "any" })).toBe(
    "za mało szukanych kolorów (3% < 5%)",
  );
  expect(rejectReason(diagnostics({ kind: "below_floor" }), [60, 5], { combinator: "all" })).toBe(
    "za mało koloru 2 (0,5% < 5%)",
  );
  expect(
    rejectReason(diagnostics({ kind: "above_ceiling", signal: 1 }), [10, 45], {
      combinator: "any",
    }),
  ).toBe("kolor 2 zajmuje za dużo (4,5% > 4%)");
  expect(
    rejectReason({ ...diagnostics({ kind: "above_ceiling", signal: 3 }) }, [], {
      combinator: "any",
    }),
  ).toBe("kolor 4 zajmuje za dużo (0 > 0 px)");
});

test("counts carry their share of the ROI when the size is known", () => {
  expect(countWithShare(25, 1000)).toBe("25 px · 2,5% obszaru");
  expect(countWithShare(25, 0)).toBe("25 px");
});
