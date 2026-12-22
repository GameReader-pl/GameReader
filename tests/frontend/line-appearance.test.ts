import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { renderInspector } from "./inspector-column";
import OcrReview from "#lib/components/preset-editor/editor-ocr-review.svelte";
import OcrReadPanel from "#lib/components/preset-editor/ocr-read-panel.svelte";
import { PresetEditorState } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";
import { buildPreset, validateRois } from "#lib/components/preset-editor/preset-builder.ts";
import { fromPreset, toPreset } from "#lib/components/preset-editor/editor-roi.ts";
import {
  activeConditionCount,
  copyLineAppearance,
  learnFromLine,
  lineAppearanceError,
  MAX_APPEARANCE_COLORS,
} from "#lib/components/preset-editor/line-appearance.ts";
import {
  commands,
  type LineAppearance,
  type LineMeasurement,
  type RoiPreviewResult,
} from "#lib/bindings.ts";
import { tick } from "svelte";
import { ceilingShareFromPx, floorShareFromPx } from "#lib/components/preset-editor/pixel-share.ts";

/** Types a value and commits it the way a person does: Enter or leaving the field. */
async function typeIn(element: Element, init: { target: { value: string } }) {
  await fireEvent.input(element, init);
  await fireEvent.change(element);
}

const subtitle: LineMeasurement = {
  ink_color: [244, 244, 246],
  ink_share: 0.8,
  background: [55, 56, 76],
  height_ratio: 0.1,
};

const preview = (patch: Partial<RoiPreviewResult> = {}): RoiPreviewResult => ({
  after_png: "after",
  recognized: [],
  rejected_text: null,
  rejected_confidence: null,
  rejected_reason: null,
  ocr_error: null,
  signal_blocked: false,
  signal_pixel_count: 0,
  signal_pixel_counts: [],
  signal_diagnostics: null,
  appearance_rejected: [],
  ...patch,
});

let editor: PresetEditorState;
beforeEach(() => {
  vi.useFakeTimers();
  Element.prototype.scrollIntoView = vi.fn();
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  editor = new PresetEditorState();
});
afterEach(() => {
  editor.destroy();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

test("learning from a line enables text colour and height with margin", () => {
  const learned = learnFromLine(null, subtitle);
  expect(learned.ink?.colors).toEqual([{ color: [244, 244, 246], tolerance: 48 }]);
  expect(learned.ink?.min_ratio).toBeCloseTo(0.48);
  expect(learned.height).toEqual({ min_ratio: 0.063, max_ratio: 0.16 });
  // Unboxed subtitles show the scene behind them, so the background is
  // never turned on implicitly.
  expect(learned.background).toBeNull();
  expect(activeConditionCount(learned)).toBe(2);
});

test("learning again only widens what passes", () => {
  const dark: LineMeasurement = {
    ink_color: [12, 12, 12],
    ink_share: 0.4,
    background: [55, 56, 76],
    height_ratio: 0.2,
  };
  const first = learnFromLine(null, subtitle);
  const withBox = { ...first, background: { colors: [] } };
  const second = learnFromLine(withBox, dark);
  expect(second.ink?.colors?.map((c) => c.color)).toEqual([
    [244, 244, 246],
    [12, 12, 12],
  ]);
  expect(second.ink?.min_ratio).toBeCloseTo(0.24);
  expect(second.background?.colors).toEqual([{ color: [55, 56, 76], tolerance: 32 }]);
  expect(second.height).toEqual({ min_ratio: 0.063, max_ratio: 0.32 });
  // A colour already covered is not duplicated.
  const third = learnFromLine(second, { ...subtitle, ink_color: [250, 250, 250] });
  expect(third.ink?.colors).toHaveLength(2);
});

test("a full colour list is not extended", () => {
  const full: LineAppearance = {
    ink: {
      colors: Array.from({ length: MAX_APPEARANCE_COLORS }, (_, i) => ({
        color: [i * 30, 0, 0] as [number, number, number],
        tolerance: 5,
      })),
      min_ratio: 0.3,
    },
    background: null,
    height: null,
  };
  expect(learnFromLine(full, subtitle).ink?.colors).toHaveLength(MAX_APPEARANCE_COLORS);
});

test("validation mirrors the backend", () => {
  expect(lineAppearanceError(null, true)).toBeNull();
  const ok = learnFromLine(null, subtitle);
  expect(lineAppearanceError(ok, false)).toBeNull();
  expect(lineAppearanceError(ok, true)).toMatch(/obrotem/);
  expect(lineAppearanceError({ ...ok, ink: { colors: [], min_ratio: 0 } }, false)).toMatch(
    /udział koloru liter/,
  );
  expect(lineAppearanceError({ ...ok, height: { min_ratio: 0.5, max_ratio: 0.2 } }, false)).toMatch(
    /minimalna wysokość/,
  );
  expect(lineAppearanceError({ ...ok, height: { min_ratio: -1, max_ratio: 0.2 } }, false)).toMatch(
    /0–100%/,
  );
  const tooMany = {
    ...ok,
    background: {
      colors: Array.from({ length: MAX_APPEARANCE_COLORS + 1 }, () => ({
        color: [0, 0, 0] as [number, number, number],
        tolerance: 5,
      })),
    },
  };
  expect(lineAppearanceError(tooMany, false)).toMatch(/kolorów tła/);
});

test("the check survives editor and save round trips", () => {
  const appearance = learnFromLine(null, subtitle);
  const roi = toPreset({ ...fromPreset(toPreset(editor.rois[0])), line_appearance: appearance });
  expect(roi.line_appearance).toEqual(appearance);
  expect(fromPreset(roi).line_appearance).toEqual(appearance);
  const saved = buildPreset({ rois: [roi] });
  expect(saved.rois[0].line_appearance).toEqual(appearance);
  expect(copyLineAppearance({ ink: { colors: [] } })).toEqual({
    ink: { colors: [], min_ratio: 0.3 },
    background: null,
    height: null,
  });
  expect(validateRois([{ ...roi, preprocessing: [{ kind: "rotate", degrees: 90 }] }])).toMatch(
    /filtr wyglądu linii/,
  );
});

test("the appearance tab toggles conditions and edits colours, share and height", async () => {
  const view = renderInspector({ editor, section: "filters" });
  await fireEvent.click(view.getByRole("switch", { name: "Filtr wyglądu" }));
  expect(editor.activeRoiPreset?.line_appearance?.ink?.colors).toEqual([
    { color: [255, 255, 255], tolerance: 48 },
  ]);
  await fireEvent.click(view.getByRole("button", { name: /^Dokładne ustawienia/ }));

  await fireEvent.click(view.getByRole("button", { name: "Dodaj kolor liter" }));
  expect(editor.activeRoiPreset?.line_appearance?.ink?.colors).toHaveLength(2);
  await fireEvent.click(view.getByRole("button", { name: "Usuń: Kolor liter 2" }));
  expect(editor.activeRoiPreset?.line_appearance?.ink?.colors).toHaveLength(1);

  await typeIn(view.getByLabelText("Minimalny udział koloru w linii (%)"), {
    target: { value: "40" },
  });
  expect(editor.activeRoiPreset?.line_appearance?.ink?.min_ratio).toBeCloseTo(0.4);
  await typeIn(view.getByLabelText("Minimalny udział koloru w linii (%)"), {
    target: { value: "0" },
  });
  expect(view.getByText("Podaj wartość większą od 0 i najwyżej 100%.")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("switch", { name: "Warunek: Kolor tła" }));
  expect(editor.activeRoiPreset?.line_appearance?.background?.colors).toHaveLength(1);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj kolor tła" }));
  await fireEvent.click(view.getByRole("button", { name: "Usuń: Kolor tła 1" }));
  expect(editor.activeRoiPreset?.line_appearance?.background?.colors).toHaveLength(1);

  await fireEvent.click(view.getByRole("switch", { name: "Warunek: Wysokość liter" }));
  expect(editor.activeRoiPreset?.line_appearance?.height).toEqual({
    min_ratio: 0,
    max_ratio: 1,
  });
  // No screenshot: the height stays a percentage, nothing is guessed.
  const pctFrom = view.getByLabelText("Wysokość liter od (% wysokości obszaru)");
  const pctTo = view.getByLabelText("Wysokość liter do (% wysokości obszaru)");
  await typeIn(pctFrom, { target: { value: "50" } });
  expect(editor.activeRoiPreset?.line_appearance?.height?.min_ratio).toBe(0.5);
  // A range that makes no sense is explained and not saved, never swapped.
  await typeIn(pctTo, { target: { value: "20" } });
  expect(view.getByText("„Od” (50%) nie może być większe od „do” (20%).")).toBeInTheDocument();
  expect(editor.activeRoiPreset?.line_appearance?.height?.max_ratio).toBe(1);
  await typeIn(pctTo, { target: { value: "150" } });
  expect(view.getByText("Wpisz wartość od 0 do 100%.")).toBeInTheDocument();
  await typeIn(pctTo, { target: { value: "80" } });
  expect(editor.activeRoiPreset?.line_appearance?.height).toEqual({
    min_ratio: 0.5,
    max_ratio: 0.8,
  });

  editor.addStep(0, "rotate");
  await tick();
  expect(view.getByRole("alert")).toHaveTextContent("nie działa z obrotem obrazu");

  await fireEvent.click(view.getByRole("switch", { name: "Warunek: Kolor liter" }));
  expect(editor.activeRoiPreset?.line_appearance?.ink).toBeNull();
  await fireEvent.click(view.getByRole("switch", { name: "Filtr wyglądu" }));
  expect(editor.activeRoiPreset?.line_appearance).toBeNull();
});

test("line height is typed in pixels of the screenshot and stored as exact shares", async () => {
  editor.frames = [
    {
      id: "f",
      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 1000,
      height: 500,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  editor.toggleLineAppearance(0);
  editor.toggleAppearanceCondition(0, "height", true);
  const view = renderInspector({ editor, section: "filters" });
  await fireEvent.click(view.getByRole("button", { name: /^Dokładne ustawienia/ }));
  // The default ROI is 150 px tall on this frame; the full range reads 0–150.
  const from = view.getByLabelText("Wysokość liter od (px)");
  const to = view.getByLabelText("Wysokość liter do (px)");
  expect(from).toHaveValue(0);
  expect(to).toHaveValue(150);
  expect(view.getAllByTestId("px-reference-note").at(-1)).toHaveTextContent(
    "Piksele na zrzucie 1000×500 (obszar 1000×150 px)",
  );

  await typeIn(from, { target: { value: "20" } });
  await typeIn(to, { target: { value: "40" } });
  const height = editor.activeRoiPreset!.line_appearance!.height!;
  expect(height).toEqual({
    min_ratio: floorShareFromPx(20, 150),
    max_ratio: ceilingShareFromPx(40, 150),
  });
  expect(from).toHaveValue(20);
  expect(to).toHaveValue(40);
  // Both ends are inclusive at exactly those pixels, as the gate compares.
  const ratio = (px: number) => Math.fround(px / 150);
  const min = Math.fround(height.min_ratio ?? Number.NaN);
  const max = Math.fround(height.max_ratio ?? Number.NaN);
  expect(ratio(20) >= min).toBe(true);
  expect(ratio(19) >= min).toBe(false);
  expect(ratio(40) <= max).toBe(true);
  expect(ratio(41) <= max).toBe(false);

  // The share that is saved is shown under the range.
  expect(view.getByText("≈ 13–27% wysokości obszaru")).toBeInTheDocument();

  await typeIn(from, { target: { value: "50" } });
  expect(view.getByText("„Od” (50 px) nie może być większe od „do” (40 px).")).toBeInTheDocument();
  expect(editor.activeRoiPreset?.line_appearance?.height).toEqual(height);
  await typeIn(to, { target: { value: "160" } });
  expect(view.getByText("Obszar ma 150 px — wpisz wartość od 0 do 150 px.")).toBeInTheDocument();
  expect(editor.activeRoiPreset?.line_appearance?.height).toEqual(height);

  // A learned range (stored as shares) reads in pixels too, decoded through
  // the gate's own comparison: f32(24 / 150) equals f32(0.16), so 24 px is kept.
  editor.updateLineAppearance(0, (a) => ({ ...a, height: { min_ratio: 0.063, max_ratio: 0.16 } }));
  await tick();
  expect(from).toHaveValue(10);
  expect(to).toHaveValue(24);
});

test("appearance colours are sampled from the frame into the right list", async () => {
  editor.frames = [
    {
      id: "f",
      base64: "png",
      thumbBlobUrl: "blob:f",
      width: 100,
      height: 50,
      originLabel: "Frame",
    },
  ];
  editor.activeFrameId = "f";
  editor.toggleLineAppearance(0);
  editor.toggleAppearanceCondition(0, "background", true);
  const view = renderInspector({ editor, section: "filters" });
  await fireEvent.click(view.getByRole("button", { name: /^Dokładne ustawienia/ }));
  await fireEvent.click(view.getByRole("button", { name: "Pobierz ze zrzutu: Kolor tła 1" }));
  const sampling = editor.signalSampling;
  expect(sampling).toMatchObject({ list: "appearance_background", label: "Kolor tła 1" });
  expect(editor.applySignalSample(sampling!.token, [55, 56, 76])).toBe(true);
  expect(editor.activeRoiPreset?.line_appearance?.background?.colors?.[0].color).toEqual([
    55, 56, 76,
  ]);
  expect(editor.activeRoiPreset?.line_appearance?.ink?.colors?.[0].color).toEqual([255, 255, 255]);
  await fireEvent.click(view.getByRole("button", { name: "Pobierz ze zrzutu: Kolor liter 1" }));
  expect(editor.signalSampling?.list).toBe("appearance_ink");
  await fireEvent.click(view.getByRole("button", { name: "Anuluj pobieranie: Kolor liter 1" }));
  expect(editor.signalSampling).toBeNull();
});

test("the OCR panel lists removed lines and learns from kept and removed ones", async () => {
  const onLearnLine = vi.fn();
  const view = render(OcrReadPanel, {
    loading: false,
    error: null,
    multiLine: false,
    onReadOcr: vi.fn(),
    onLearnLine,
    result: preview({
      recognized: [{ text: "Mówię ci,", confidence: 0.95, bbox: null, appearance: subtitle }],
      appearance_rejected: [
        {
          line: {
            text: "BRR RRT",
            confidence: 0.9,
            bbox: null,
            appearance: { ...subtitle, ink_color: [200, 30, 40], background: [240, 240, 240] },
          },
          miss: "ink",
        },
      ],
    }),
  });
  expect(view.getByText("BRR RRT")).toBeInTheDocument();
  expect(view.getByText("Nie pasuje: kolor liter")).toBeInTheDocument();
  expect(view.getByText(/litery 200\/30\/40 · tło 240\/240\/240/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "To jest napis" }));
  expect(onLearnLine).toHaveBeenCalledWith(subtitle);
  await fireEvent.click(view.getByRole("button", { name: "To też jest napis" }));
  expect(onLearnLine).toHaveBeenLastCalledWith(
    expect.objectContaining({ ink_color: [200, 30, 40] }),
  );

  await view.rerender({
    result: preview({
      rejected_reason: "line_appearance",
      rejected_text: "BRR RRT",
      appearance_rejected: [],
    }),
  });
  expect(view.getByText("Odrzucone (wygląd linii):")).toBeInTheDocument();
});

test("the OCR review learns from any line and points to the filter when nothing was read", async () => {
  const runOcr = vi.spyOn(editor, "runOcr").mockResolvedValue(undefined);
  // The real getter keys the result to the ROI; learning changes the ROI and
  // would hide it before the re-read lands, so pin it for this view.
  const rejected = [
    {
      line: { text: "BRR RRT", confidence: 0.9, bbox: null, appearance: null },
      miss: "height" as const,
    },
  ];
  let result = preview({
    recognized: [{ text: "Mówię ci,", confidence: 0.95, bbox: null, appearance: subtitle }],
    appearance_rejected: rejected,
  });
  Object.defineProperty(editor, "ocrResult", { get: () => result });
  const onSection = vi.fn();
  const view = render(OcrReview, { editor, section: "filters", onSection });
  await fireEvent.click(view.getByRole("button", { name: "To jest napis" }));
  expect(editor.activeRoiPreset?.line_appearance?.ink?.colors?.[0].color).toEqual([244, 244, 246]);
  expect(runOcr).toHaveBeenCalled();
  view.unmount();

  // Every section is on screen, so learning is offered whatever is pointed at;
  // junk dropped beside a read subtitle is a result, not a problem.
  const other = render(OcrReview, { editor, section: "area", onSection });
  expect(other.getByRole("button", { name: "To jest napis" })).toBeInTheDocument();
  expect(other.getByText("BRR RRT")).toBeInTheDocument();
  expect(other.queryByRole("button", { name: "Popraw filtr wyglądu" })).toBeNull();
  other.unmount();

  result = preview({ appearance_rejected: rejected });
  const empty = render(OcrReview, { editor, section: "area", onSection });
  await fireEvent.click(empty.getByRole("button", { name: "Popraw filtr wyglądu" }));
  expect(onSection).toHaveBeenCalledWith("filters");
});
