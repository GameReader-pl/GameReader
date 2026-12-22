// @vitest-environment node
import { expect, test } from "vitest";
import {
  blankEditorRoi,
  copyCenterLineFilter,
  copyMultiLine,
  fromPreset,
  toPreset,
} from "#lib/components/preset-editor/editor-roi.ts";
import {
  moveItem,
  newPipelineStep,
  toSteps,
  wrapSteps,
} from "#lib/components/preset-editor/pipeline-model.ts";
import { anchoredGeometry } from "#lib/components/preset-editor/roi-geometry.ts";
import { buildPreset, validateRois } from "#lib/components/preset-editor/preset-builder.ts";
import {
  copySpeakerLabel,
  customPatternError,
  legacySpeakerLabel,
} from "#lib/components/preset-editor/speaker-label.ts";
import type { RoiPreset, PreprocessingStep } from "#lib/bindings.ts";

const roi = (overrides: Partial<RoiPreset> = {}): RoiPreset => ({
  name: "Subtitles",
  rect: { x: 0.1, y: 0.8, width: 0.8, height: 0.1 },
  preprocessing: [],
  ...overrides,
});

test("pipeline steps have stable unique IDs, filter bypassed steps, and reorder immutably", () => {
  const step: PreprocessingStep = { kind: "grayscale" };
  const pipeline = wrapSteps([step, step]);
  expect(pipeline[0].id).not.toBe(pipeline[1].id);
  expect(newPipelineStep(step).enabled).toBe(true);
  pipeline[1].enabled = false;
  expect(toSteps(pipeline)).toEqual([step]);
  expect(toSteps(pipeline)[0]).not.toBe(step);
  expect(moveItem(["a", "b", "c"], 0, 2)).toEqual(["b", "c", "a"]);
  for (const [from, to] of [
    [0, 0],
    [-1, 1],
    [0, -1],
    [3, 0],
    [0, 3],
  ]) {
    expect(moveItem(pipeline, from, to)).toBe(pipeline);
  }
});

test("ROI wire conversion deep copies editable nested state and fills optional defaults", () => {
  const original = roi({
    geometry: anchoredGeometry({ width: 1920, height: 1080 }, "bottom_center"),
    preprocessing: [{ kind: "grayscale" }],
    signal_detection: {
      signals: [{ color: [1, 2, 3], tolerance: 10 }],
      combinator: "any",
      min_signal_pixels: 1,
    } as never,
    center_line_filter: { bands: [{ start_ratio: 0.1, width_ratio: 0.2 }] },
    multi_line: { coalesce_frames: 1, forget_frames: 5 },
  });
  const editor = fromPreset(original);
  const wire = toPreset(editor);
  expect(wire.rect).toEqual(original.rect);
  expect(wire.rect).not.toBe(original.rect);
  expect(wire.signal_detection?.signals?.[0].color).not.toBe(
    original.signal_detection?.signals?.[0].color,
  );
  expect(wire.center_line_filter?.bands).not.toBe(original.center_line_filter?.bands);
  expect(wire.geometry).not.toBe(original.geometry);
  expect(buildPreset({ rois: [original] }).rois[0].rect).not.toBe(original.rect);
  const blank = blankEditorRoi("Blank", original.rect);
  expect(toPreset(blank)).toMatchObject({
    name: "Blank",
    preprocessing: [],
    signal_detection: null,
    multi_line: null,
  });
  expect(fromPreset(roi()).geometry).toEqual({ mode: "stretch" });
  expect(copyCenterLineFilter(null)).toBeNull();
  expect(copyMultiLine(undefined)).toBeNull();
  expect(copyMultiLine({} as never)).toEqual({ coalesce_frames: 0, forget_frames: 5 });
  expect(buildPreset({ rois: [roi()] }).rois[0].strip_speaker_prefix).toBe(false);
});

test("ROI validation rejects invalid names, rectangles, reference frames and tracking bounds", () => {
  expect(validateRois([roi()])).toBeNull();
  expect(validateRois([])).toContain("Dodaj obszar napisów");
  expect(validateRois([roi({ name: " " })])).toContain("Wpisz nazwę");
  expect(validateRois([roi({ name: "x".repeat(129) })])).toContain("128");
  expect(validateRois([roi(), roi()])).toContain("Dwa obszary");
  for (const rect of [
    { x: -1 },
    { y: -1 },
    { width: 2 },
    { height: 2 },
    { width: 0 },
    { height: 0 },
  ]) {
    expect(validateRois([roi({ rect: { ...roi().rect, ...rect } })])).toContain(
      "ramka musi mieścić się",
    );
  }
  expect(validateRois([roi({ geometry: anchoredGeometry({ width: 0, height: 100 }) })])).toContain(
    "brak rozmiaru ekranu",
  );
  expect(validateRois([roi({ geometry: anchoredGeometry({ width: 100, height: 0 }) })])).toContain(
    "brak rozmiaru ekranu",
  );
  for (const coalesce_frames of [-1, 11, 1.5])
    expect(validateRois([roi({ multi_line: { coalesce_frames, forget_frames: 5 } })])).toContain(
      "czekanie na resztę",
    );
  for (const forget_frames of [0, 61, 1.5])
    expect(validateRois([roi({ multi_line: { coalesce_frames: 0, forget_frames } })])).toContain(
      "przerwa przed powtórką",
    );
  expect(
    validateRois([roi({ multi_line: { coalesce_frames: 10, forget_frames: 60 } })]),
  ).toBeNull();
});

test.each([
  [NaN, 0.1],
  [0, Infinity],
  [-0.1, 0.1],
  [1.1, 0.1],
  [0, 0],
  [0, 1.1],
  [0.8, 0.3],
])("center-line validation rejects band %s/%s", (start_ratio, width_ratio) => {
  expect(
    validateRois([roi({ center_line_filter: { bands: [{ start_ratio, width_ratio }] } })]),
  ).toContain("pas 1");
});

test("speaker labels: legacy presets round-trip unchanged and new ROIs get the defaults", () => {
  // Written before `speaker_label` existed — must save exactly as loaded.
  const legacy = toPreset(fromPreset(roi({ strip_speaker_prefix: true })));
  expect(legacy.speaker_label).toBeNull();
  expect(legacy.strip_speaker_prefix).toBe(true);
  expect(buildPreset({ rois: [roi({ strip_speaker_prefix: true })] }).rois[0]).toMatchObject({
    strip_speaker_prefix: true,
    speaker_label: null,
  });

  const fresh = toPreset(blankEditorRoi("New", { x: 0, y: 0, width: 1, height: 1 }));
  // A new ROI strips nothing until the author picks a pattern.
  expect(fresh.speaker_label).toEqual({
    patterns: [],
    custom_patterns: [],
    line_color: null,
  });
  expect(fresh.strip_speaker_prefix).toBe(false);

  // The legacy flag follows the colon pattern so an older app still strips it.
  const bracketOnly = buildPreset({
    rois: [
      roi({
        strip_speaker_prefix: true,
        speaker_label: { patterns: ["bracket_prefix"], line_color: { keep: [] } },
      }),
    ],
  }).rois[0];
  expect(bracketOnly.strip_speaker_prefix).toBe(false);
  expect(bracketOnly.speaker_label).toEqual({
    patterns: ["bracket_prefix"],
    custom_patterns: [],
    line_color: { keep: [], drop: [], min_ratio: 0.02, trim_inline_labels: false },
  });
  expect(legacySpeakerLabel(false).patterns).toEqual([]);
  expect(copySpeakerLabel(undefined)).toBeNull();
});

test("speaker label validation mirrors the Rust rules", () => {
  expect(customPatternError("[{name}]")).toBeNull();
  expect(customPatternError("{NAME}:")).toBeNull();
  expect(customPatternError("[NAME]")).toContain("{name}");
  expect(customPatternError("x".repeat(33))).toContain("32");

  const withLabel = (
    speaker_label: RoiPreset["speaker_label"],
    preprocessing = [] as PreprocessingStep[],
  ) => validateRois([roi({ speaker_label, preprocessing })]);
  expect(withLabel({ patterns: ["name_line"], custom_patterns: ["[{name}]"] })).toBeNull();
  expect(withLabel({ custom_patterns: ["ok {name}:", "bad"] })).toContain("zapis imienia 2");
  expect(withLabel({ custom_patterns: Array(9).fill("[{name}]") })).toContain("8");
  expect(withLabel({ line_color: { min_ratio: 0 } })).toContain("(0, 1]");
  const white = { color: [255, 255, 255] as [number, number, number], tolerance: 40 };
  expect(withLabel({ line_color: { keep: Array(9).fill(white) } })).toContain("8 kolorów");
  const rotate: PreprocessingStep = { kind: "rotate", degrees: 2 };
  expect(withLabel({ line_color: { keep: [white] } }, [rotate])).toContain("obrotem");
  // An empty colour rule is inert, exactly like `speaker_line_color()`.
  expect(withLabel({ line_color: { keep: [] } }, [rotate])).toBeNull();
});

test("signal mask fields survive editing and saving, and invalid shares are rejected", () => {
  const signal_detection = {
    signals: [{ color: [255, 255, 255] as [number, number, number], tolerance: 5, max_ratio: 0.3 }],
    combinator: "all" as const,
    min_signal_pixels: 120,
    min_ratio: 0.01,
    exclude: [{ color: [200, 200, 210] as [number, number, number], tolerance: 4 }],
  };
  const original = roi({ signal_detection });
  expect(toPreset(fromPreset(original)).signal_detection).toEqual(signal_detection);
  expect(buildPreset({ rois: [original] }).rois[0].signal_detection).toEqual(signal_detection);
  expect(validateRois([original])).toBeNull();

  const legacy = { signals: [], combinator: "any" as const, min_signal_pixels: 4 };
  expect(
    JSON.stringify(
      buildPreset({ rois: [roi({ signal_detection: legacy })] }).rois[0].signal_detection,
    ),
  ).toBe(JSON.stringify(legacy));

  expect(
    validateRois([roi({ signal_detection: { ...signal_detection, min_ratio: 1.2 } })]),
  ).toMatch(/Obszar „Subtitles”: minimalny udział maski/);
  expect(
    validateRois([roi({ signal_detection: { ...signal_detection, min_ratio: 0.5 } })]),
  ).toMatch(/kolor 1 ma maksimum poniżej minimum/);
});

// Presets in the repository never had `ui_scale`; saving them through the
// editor must not add one, and an author's choice must survive the trip.
import brokenSword from "../../tweaks/broken-sword-shadow-of-the-templars-reforged/preset.json";
import callOfDuty2 from "../../tweaks/call-of-duty-2/preset.json";
import gta3de from "../../tweaks/gta3de/preset.json";
import mafia2 from "../../tweaks/mafia-2/preset.json";
import metroExodus from "../../tweaks/metro-exodus/preset.json";
import type { Preset as WirePreset } from "#lib/bindings.ts";

test.each([
  ["broken-sword", brokenSword],
  ["call-of-duty-2", callOfDuty2],
  ["gta3de", gta3de],
  ["mafia-2", mafia2],
  ["metro-exodus", metroExodus],
])("%s keeps its geometry byte for byte through the editor", (_, preset) => {
  const rois = (preset as unknown as WirePreset).rois;
  const saved = buildPreset({ rois: rois.map((roi) => toPreset(fromPreset(roi))) });
  saved.rois.forEach((roi, i) => {
    expect(JSON.stringify(roi.geometry)).toBe(JSON.stringify(rois[i].geometry));
    expect(roi.geometry).not.toHaveProperty("ui_scale");
  });
});

test("a fixed interface scale survives the editor and saving", () => {
  const roi = blankEditorRoi(
    "fixed",
    { x: 0.25, y: 0.85, width: 0.5, height: 0.1 },
    {
      mode: "anchored",
      reference: { width: 1920, height: 1080 },
      anchor: "bottom_center",
      ui_scale: "fixed",
    },
  );
  const saved = buildPreset({ rois: [toPreset(fromPreset(toPreset(roi)))] });
  expect(saved.rois[0].geometry).toEqual({
    mode: "anchored",
    reference: { width: 1920, height: 1080 },
    anchor: "bottom_center",
    ui_scale: "fixed",
  });
});
