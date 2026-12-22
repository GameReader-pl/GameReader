// @vitest-environment node
import { expect, test } from "vitest";

import type { SubtitleDetectionConfig, SubtitleSignal } from "#lib/bindings.ts";
import {
  colorModelOf,
  describeTolerance,
  hsvFromRgb,
  isOutline,
  legacyTolerance,
  signalMatches,
} from "#lib/components/preset-editor/color-model.ts";
import {
  copySignalDetection,
  signalDetectionError,
  signalModelError,
} from "#lib/components/preset-editor/signal-detection-model.ts";
import {
  copySpeakerLabel,
  speakerLabelError,
} from "#lib/components/preset-editor/speaker-label.ts";

const red: SubtitleSignal = { color: [204, 73, 47], tolerance: 10 };

test("integer HSV matches gr-core's Hsv::from_rgb", () => {
  expect(hsvFromRgb(204, 73, 47)).toEqual({ hue: 9, saturation: 196, value: 204 });
  expect(hsvFromRgb(255, 0, 128).hue).toBe(330);
  expect(hsvFromRgb(0, 0, 0)).toEqual({ hue: 0, saturation: 0, value: 0 });
});

test("each colour model is picked and described the way the editor shows it", () => {
  expect(colorModelOf(red)).toBe("cube");
  expect(describeTolerance(red)).toBe("tolerancja 10");
  const rgb = { ...red, tolerance_rgb: [4, 20, 6] as [number, number, number] };
  expect(colorModelOf(rgb)).toBe("rgb");
  expect(describeTolerance(rgb)).toBe("tolerancja R/G/B 4/20/6");
  const hsv = { ...red, hsv: { hue: 8, saturation: 50, value: 60 } };
  expect(colorModelOf(hsv)).toBe("hsv");
  expect(describeTolerance(hsv)).toBe("HSV ±8° / S ±50 / V ±60");
});

test("the legacy tolerance is never narrower than the model it stands in for", () => {
  expect(legacyTolerance(red)).toBe(10);
  expect(legacyTolerance({ ...red, tolerance_rgb: [4, 20, 6] })).toBe(20);
  const hsv: SubtitleSignal = { ...red, hsv: { hue: 8, saturation: 50, value: 60 } };
  const wide = legacyTolerance(hsv);
  // A darker shade of the same red passes HSV, so the cube must cover it too.
  expect(signalMatches(hsv, 150, 52, 34)).toBe(true);
  expect(signalMatches({ ...red, tolerance: wide }, 150, 52, 34)).toBe(true);
  expect(legacyTolerance({ ...red, hsv: { hue: 180, saturation: 255, value: 255 } })).toBe(255);
});

test("an outline is a colour box when set, else a luma contrast", () => {
  const contrast = { color: null, tolerance: 0, min_contrast: 100, radius: 1 };
  expect(isOutline(contrast, [255, 255, 255], [0, 0, 0])).toBe(true);
  expect(isOutline(contrast, [255, 255, 255], [200, 200, 200])).toBe(false);
  const colored = {
    color: [0, 0, 0] as [number, number, number],
    tolerance: 10,
    min_contrast: 0,
    radius: 1,
  };
  expect(isOutline(colored, [255, 255, 255], [8, 9, 10])).toBe(true);
  expect(isOutline(colored, [255, 255, 255], [11, 0, 0])).toBe(false);
});

test("validation mirrors SubtitleSignal::validate for both models and the outline", () => {
  expect(signalModelError(red)).toBeNull();
  expect(
    signalModelError({
      ...red,
      tolerance_rgb: [1, 1, 1],
      hsv: { hue: 1, saturation: 1, value: 1 },
    }),
  ).toMatch(/nie obie/);
  expect(signalModelError({ ...red, hsv: { hue: 181, saturation: 1, value: 1 } })).toMatch(/0–180/);
  const outline = { color: null, tolerance: 0, min_contrast: 50, radius: 4 };
  expect(signalModelError({ ...red, outline })).toMatch(/1–3 px/);
  const cfg: SubtitleDetectionConfig = {
    signals: [red],
    combinator: "any",
    min_signal_pixels: 1,
    exclude: [{ ...red, hsv: { hue: 200, saturation: 0, value: 0 } }],
  };
  expect(signalDetectionError(cfg)).toMatch(/odcienia/);
});

test("copies keep every colour model field without aliasing the original", () => {
  const signal: SubtitleSignal = {
    ...red,
    tolerance_rgb: [1, 2, 3],
    outline: { color: [0, 0, 0], tolerance: 4, min_contrast: 0, radius: 2 },
  };
  const copy = copySignalDetection({ signals: [signal], combinator: "all", min_signal_pixels: 5 });
  expect(copy?.signals?.[0]).toEqual(signal);
  expect(copy?.signals?.[0].tolerance_rgb).not.toBe(signal.tolerance_rgb);
  expect(copy?.signals?.[0].outline?.color).not.toBe(signal.outline?.color);
  // A legacy signal keeps its original two-key JSON shape.
  expect(
    Object.keys(
      copySignalDetection({ signals: [red], combinator: "all", min_signal_pixels: 5 })!.signals![0],
    ),
  ).toEqual(["color", "tolerance"]);
});

test("speaker line colours keep their R/G/B tolerance and are validated like mask colours", () => {
  const label = {
    patterns: [],
    custom_patterns: [],
    line_color: {
      keep: [{ ...red, tolerance_rgb: [3, 4, 5] as [number, number, number] }],
      drop: [],
      min_ratio: 0.02,
    },
  };
  expect(copySpeakerLabel(label)?.line_color?.keep?.[0].tolerance_rgb).toEqual([3, 4, 5]);
  expect(speakerLabelError(label, false)).toBeNull();
  const broken = {
    ...label,
    line_color: {
      ...label.line_color,
      drop: [{ ...red, hsv: { hue: 300, saturation: 0, value: 0 } }],
    },
  };
  expect(speakerLabelError(broken, false)).toMatch(/^kolor imion: /);
});
