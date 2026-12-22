import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { PresetEditorState } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";
import { buildPreset } from "#lib/components/preset-editor/preset-builder.ts";
import { commands, type RoiPreviewResult } from "#lib/bindings.ts";
import { deferred } from "./deferred";

let state: PresetEditorState;
const frame = (id: string) => ({
  id,
  base64: id,
  originLabel: id,

  thumbBlobUrl: `blob:${id}`,
  width: 1920,
  height: 1080,
});
const result = (text: string) =>
  ({
    recognized: [{ text }],
    signal_blocked: false,
    signal_pixel_count: 10,
    ocr_error: null,
  }) as RoiPreviewResult;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("URL", URL);
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  state = new PresetEditorState();
});
afterEach(() => {
  state.destroy();
  vi.unstubAllGlobals();
});

test("ROI selection, deletion and anchoring maintain valid editor state", () => {
  expect(state.activeRoi?.name).toBe("napisy");
  state.addRoi();
  expect(state.activeRoiIdx).toBe(1);
  state.frames = [frame("one")];
  state.setActiveFrame("one");
  state.addRoi();
  expect(state.activeRoi?.geometry).toEqual({
    mode: "anchored",
    reference: { width: 1920, height: 1080 },
  });
  state.setRoiAnchor(2, "bottom_center");
  state.updateRoiRect(2, { x: 0, y: 0.8, width: 1, height: 0.2 });
  expect(state.activeRoi?.geometry).toMatchObject({ anchor: "bottom_center" });
  state.updateRoiName(2, "Dialog");
  state.setStripSpeakerPrefix(2, true);
  expect(state.roiPresets[2]).toMatchObject({ name: "Dialog", strip_speaker_prefix: true });
  state.deleteRoi(0);
  expect(state.activeRoiIdx).toBe(1);
  state.selectRoi(0);
  expect(state.activeRoiIdx).toBe(0);
  state.selectRoi(99);
  expect(state.activeRoiIdx).toBe(0);
  state.deleteRoi(0);
  state.deleteRoi(0);
  expect(state.activeRoiIdx).toBe(-1);
  expect(state.activeRoiPreset).toBeNull();
  state.deleteRoi(0);
  expect(state.roisForCanvas).toEqual([]);
});

test("pipeline editing supports duplication, bypass, reorder and template replacement", () => {
  state.addStep(0, "grayscale");
  state.addStep(0, "invert");
  state.duplicateStep(0, 0);
  expect(state.activeRoi?.pipeline).toHaveLength(3);
  expect(state.activeRoi?.pipeline[0].id).not.toBe(state.activeRoi?.pipeline[1].id);
  state.toggleStepEnabled(0, 0);
  expect(state.activeRoiPreset?.preprocessing).toHaveLength(2);
  state.moveStep(0, 2, 0);
  expect(state.activeRoi?.pipeline[0].step.kind).toBe("invert");
  state.updateStep(0, 0, { kind: "rotate", degrees: 10 });
  expect(state.activeRoiPreset?.preprocessing?.[0]).toEqual({ kind: "rotate", degrees: 10 });
  state.setPreviewUpTo(2);
  state.removeStep(0, 2);
  expect(state.previewUpToIndex).toBeNull();
  state.applyTemplate(0, [{ kind: "grayscale" }]);
  expect(state.activeRoiPreset?.preprocessing).toEqual([{ kind: "grayscale" }]);
  state.clearPipeline(0);
  expect(state.activeRoiPreset?.preprocessing).toEqual([]);
});

test("signal, center-line and tracking controls serialize only enabled configuration", () => {
  state.toggleSignalDetection(0);
  state.addSignal(0);
  state.addSignal(0);
  expect(state.activeRoi?.signal_detection?.signals).toHaveLength(2);
  state.removeSignal(0, 0);
  expect(state.activeRoi?.signal_detection?.signals).toHaveLength(1);
  state.toggleSignalDetection(0);
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.toggleCenterLineFilter(0);
  expect(state.activeRoi?.center_line_filter?.bands).toHaveLength(1);
  state.addCenterLineBand(0);
  state.updateCenterLineBand(0, 1, { start_ratio: 0.1 });
  expect(state.activeRoi?.center_line_filter?.bands?.[1].start_ratio).toBe(0.1);
  state.removeCenterLineBand(0, 0);
  expect(state.activeRoi?.center_line_filter?.bands).toHaveLength(1);
  state.toggleCenterLineFilter(0);
  expect(state.activeRoi?.center_line_filter).toBeNull();
  state.toggleMultiLine(0);
  state.updateMultiLine(0, { forget_frames: 10 });
  expect(state.activeRoi?.multi_line).toEqual({ coalesce_frames: 0, forget_frames: 10 });
  state.toggleMultiLine(0);
  expect(state.activeRoi?.multi_line).toBeNull();
});

test("signal sampling writes only to its captured target and rejects stale sessions", () => {
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  state.toggleSignalDetection(0);
  state.addSignal(0);
  state.addSignal(0);

  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const firstToken = state.signalSampling!.token;
  state.addSignal(0); // signal-list mutation cancels the live target
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(firstToken, [1, 2, 3])).toBe(false);

  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const token = state.signalSampling!.token;
  expect(state.applySignalSample(token, [18, 52, 86])).toBe(true);
  expect(state.activeRoi?.signal_detection?.signals?.[0].color).toEqual([18, 52, 86]);
  expect(state.activeRoi?.signal_detection?.signals?.[1].color).toEqual([255, 255, 255]);
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(token, [0, 0, 0])).toBe(false);

  const signals = state.activeRoi!.signal_detection!.signals!;
  signals[1] = { ...signals[1], tolerance: 32 };
  expect(state.beginSignalSampling(0, 1)).toBe(true);
  const reorderToken = state.signalSampling!.token;
  state.activeRoi!.signal_detection!.signals = [signals[1], signals[0]];
  expect(state.applySignalSample(reorderToken, [9, 9, 9])).toBe(false);
  expect(state.activeRoi?.signal_detection?.signals?.[0].color).toEqual([255, 255, 255]);
  expect(state.activeRoi?.signal_detection?.signals?.[1].color).toEqual([18, 52, 86]);
});

test("signal sampling refuses missing frames and ends on frame, ROI or editor changes", () => {
  state.toggleSignalDetection(0);
  state.addSignal(0);
  expect(state.beginSignalSampling(0, 0)).toBe(false);

  state.frames = [frame("one"), frame("two")];
  state.activeFrameId = "one";
  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const frameToken = state.signalSampling!.token;
  state.setActiveFrame("two");
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(frameToken, [1, 2, 3])).toBe(false);

  state.setActiveFrame("one");
  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const roiToken = state.signalSampling!.token;
  state.addRoi();
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(roiToken, [1, 2, 3])).toBe(false);

  state.selectRoi(0);
  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const deleteToken = state.signalSampling!.token;
  state.removeSignal(0, 0);
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(deleteToken, [1, 2, 3])).toBe(false);
  expect(state.beginSignalSampling(0, 0)).toBe(false);
  expect(state.beginSignalSampling(0, 99)).toBe(false);

  state.addSignal(0);
  expect(state.beginSignalSampling(0, 0)).toBe(true);
  const destroyToken = state.signalSampling!.token;
  state.destroy();
  expect(state.signalSampling).toBeNull();
  expect(state.applySignalSample(destroyToken, [1, 2, 3])).toBe(false);
});

test("signal colour edits reach the preview request, save model and persisted preset", async () => {
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  state.toggleSignalDetection(0);
  state.addSignal(0);
  const preview = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockResolvedValue(result("signal") as never);

  state.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: (cfg.signals ?? []).map((signal, index) =>
      index === 0 ? { ...signal, color: [18, 52, 86] } : signal,
    ),
  }));
  expect(state.roiPresets[0].signal_detection?.signals?.[0].color).toEqual([18, 52, 86]);
  expect(
    buildPreset({ rois: state.roiPresets }).rois[0].signal_detection?.signals?.[0].color,
  ).toEqual([18, 52, 86]);
  await vi.advanceTimersByTimeAsync(250);
  expect(preview).toHaveBeenCalled();
  const previewRoi = preview.mock.lastCall?.[1];
  expect(previewRoi?.signal_detection?.signals?.[0].color).toEqual([18, 52, 86]);
});

test("visual preview drops stale responses, caches repeated inputs and clears on frame changes", async () => {
  state.frames = [frame("one"), frame("two")];
  state.activeFrameId = "one";
  const stale = deferred<RoiPreviewResult>();
  const preview = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockReturnValueOnce(stale.promise as never)
    .mockResolvedValue(result("new") as never);
  const old = state.runVisualPreview();
  state.updateRoiName(0, "New ROI");
  await state.runVisualPreview();
  stale.resolve(result("old"));
  await old;
  expect(state.visualPreview).toEqual(result("new"));
  await state.runVisualPreview();
  expect(preview).toHaveBeenCalledTimes(2);
  state.setActiveFrame("two");
  await vi.advanceTimersByTimeAsync(250);
  expect(preview).toHaveBeenCalledTimes(3);
  state.setActiveFrame("two");
  await vi.advanceTimersByTimeAsync(250);
  expect(preview).toHaveBeenCalledTimes(3);
  state.removeFrame("two");
  expect(state.activeFrameId).toBe("one");
  expect(URL.revokeObjectURL).not.toHaveBeenCalled();
  state.removeFrame("one");
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:two");
});

test("a deleted screenshot comes back in place with its answer", () => {
  state.frames = [frame("one"), frame("two"), frame("three")];
  state.activeFrameId = "two";
  state.setFrameLabel("two", "no_text");
  state.removeFrame("two");
  state.removeFrame("missing");
  expect(state.frames.map((f) => f.id)).toEqual(["one", "three"]);
  expect(state.frameLabels).toEqual({});
  state.restoreRemovedFrame();
  state.restoreRemovedFrame();
  expect(state.frames.map((f) => f.id)).toEqual(["one", "two", "three"]);
  expect(state.frameLabels).toEqual({ two: "no_text" });
  expect(state.activeFrameId).toBe("two");
  expect(URL.revokeObjectURL).not.toHaveBeenCalled();
});

test("undo and redo restore whole areas, and one gesture is one step", () => {
  state.resetHistory();
  const edit = (change: () => void, pause = 1000) => {
    vi.advanceTimersByTime(pause);
    change();
    state.recordHistory();
  };
  expect(state.history.canUndo).toBe(false);
  edit(() => state.toggleSignalDetection(0));
  edit(() => state.addSignal(0));
  edit(() => state.toggleSignalDetection(0));
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.undo();
  expect(state.activeRoi?.signal_detection?.signals).toHaveLength(1);
  state.redo();
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.undo();

  // Typing a name is one step, and a new edit drops what could be redone.
  edit(() => state.updateRoiName(0, "D"));
  edit(() => state.updateRoiName(0, "Di"), 50);
  expect(state.history.canRedo).toBe(false);
  state.undo();
  expect(state.activeRoi?.name).toBe("napisy");

  edit(() => state.addRoi());
  edit(() => state.deleteRoi(0));
  state.undo();
  expect(state.rois.map((r) => r.name)).toEqual(["napisy", "obszar-2"]);
  while (state.history.canUndo) state.undo();
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.undo();
  expect(state.rois).toHaveLength(1);
});

test("a new area never repeats the name of an existing one", () => {
  state.addRoi();
  state.addRoi();
  state.deleteRoi(1);
  state.addRoi();
  expect(new Set(state.rois.map((r) => r.name)).size).toBe(state.rois.length);
});

test("OCR caches successes, reports errors, and verifies every frame independently", async () => {
  await state.runOcr();
  await state.verifyAll();
  state.frames = [frame("one"), frame("two")];
  state.activeFrameId = "one";
  const preview = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockResolvedValue(result("Hello") as never);
  await state.runOcr();
  await state.runOcr();
  expect(preview).toHaveBeenCalledOnce();
  expect(state.ocrResult).toEqual(result("Hello"));
  state.clearPreviews();
  preview.mockRejectedValueOnce("OCR failed");
  await state.runOcr();
  expect(state.ocrError).toBe("OCR failed");
  expect(state.ocrLoading).toBe(false);
  preview.mockRejectedValueOnce("frame failed");
  await state.verifyAll();
  expect(state.verifyResults).toHaveLength(2);
  expect(state.verifyResults?.[0].ocrError).toBe("frame failed");
  expect(state.verifyResults?.[1].recognizedCount).toBe(1);
  expect(state.verifyProgress).toEqual({ done: 2, total: 2 });
  expect(state.verifyingAll).toBe(false);
});

test("a test run goes stale when the settings or the screenshots change", async () => {
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  vi.spyOn(commands, "devRoiPreviewFromImage").mockResolvedValue(result("Hello") as never);
  expect(state.verifyStale).toBe(false);
  await state.verifyAll();
  expect(state.verifyResults?.[0].recognizedText).toEqual(["Hello"]);
  expect(state.verifyStale).toBe(false);
  // An answer changes how a result is judged, not what was read.
  state.setFrameLabel("one", "text");
  expect(state.verifyStale).toBe(false);
  state.addStep(0, "invert");
  expect(state.verifyStale).toBe(true);
  await state.verifyAll();
  expect(state.verifyStale).toBe(false);
  state.frames = [...state.frames, frame("two")];
  expect(state.verifyStale).toBe(true);
});

test("loading a preset replaces the ROIs but keeps imported screenshots", async () => {
  const shot = frame("shot");
  state.frames = [shot];
  state.activeFrameId = "shot";
  await state.loadPreset(
    { rois: [{ name: "Loaded", rect: { x: 0, y: 0, width: 1, height: 1 } }] },
    "preset.json",
  );
  expect(state.loadedPresetMeta).toEqual({ label: "preset.json" });
  expect(state.activeRoi?.name).toBe("Loaded");
  expect(state.frames).toEqual([shot]);
  expect(state.activeFrameId).toBe("shot");
  expect(state.verifyResults).toBeNull();
  await state.loadPreset({ rois: [] }, "empty.json");
  expect(state.activeRoiIdx).toBe(-1);
});

test("a new position band covers 45–55% and a band from preset.json is kept as written", async () => {
  state.toggleCenterLineFilter(0);
  state.addCenterLineBand(0);
  for (const band of state.activeRoi?.center_line_filter?.bands ?? []) {
    expect(band.enabled).toBe(true);
    expect(band.start_ratio).toBeCloseTo(0.45, 9);
    expect((band.start_ratio ?? 0) + (band.width_ratio ?? 0)).toBeCloseTo(0.55, 9);
  }
  expect(state.activeRoi?.center_line_filter?.bands).toHaveLength(2);

  const written = { start_ratio: 0.2, width_ratio: 0.6, enabled: true };
  await state.loadPreset(
    {
      rois: [
        {
          name: "Loaded",
          rect: { x: 0, y: 0, width: 1, height: 1 },
          center_line_filter: { bands: [written] },
        },
      ],
    },
    "preset.json",
  );
  expect(state.activeRoi?.center_line_filter?.bands).toEqual([written]);
});

test("late control events for a deleted ROI cannot modify a different ROI or recreate state", () => {
  state.deleteRoi(0);
  const update = vi.fn((v) => v);
  for (const idx of [-1, 0]) {
    state.updateRoiRect(idx, { x: 0, y: 0, width: 1, height: 1 });
    state.setRoiAnchor(idx, "center");
    state.updateRoiName(idx, "Late");
    state.setStripSpeakerPrefix(idx, true);
    state.addStep(idx, "invert");
    state.removeStep(idx, 0);
    state.duplicateStep(idx, 0);
    state.moveStep(idx, 0, 1);
    state.toggleStepEnabled(idx, 0);
    state.updateStep(idx, 0, { kind: "invert" });
    state.applyTemplate(idx, []);
    state.clearPipeline(idx);
    state.toggleSignalDetection(idx);
    state.updateSignalConfig(idx, update);
    state.toggleCenterLineFilter(idx);
    state.addCenterLineBand(idx);
    state.toggleMultiLine(idx);
    state.updateMultiLine(idx, { coalesce_frames: 5 });
  }
  expect(state.roiPresets).toEqual([]);
  expect(update).not.toHaveBeenCalled();
  state.addRoi();
  state.addSignal(0);
  state.addCenterLineBand(0);
  state.updateMultiLine(0, { coalesce_frames: 5 });
  state.duplicateStep(0, 99);
  state.toggleStepEnabled(0, 99);
  state.updateStep(0, 99, { kind: "invert" });
  expect(state.activeRoi?.signal_detection).toBeNull();
  expect(state.activeRoi?.center_line_filter).toBeNull();
  expect(state.activeRoi?.multi_line).toBeNull();
  expect(state.activeRoi?.pipeline).toEqual([]);
});

test("preview passes enabled step count, reports current failure and suppresses obsolete failures", async () => {
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  state.addStep(0, "invert");
  state.addStep(0, "grayscale");
  state.toggleStepEnabled(0, 0);
  state.setPreviewUpTo(1);
  const pending = deferred<RoiPreviewResult>();
  const preview = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValue(result("Fresh"));
  const old = state.runVisualPreview();
  expect(preview.mock.calls[0][4]).toBe(1);
  state.updateRoiName(0, "Changed");
  await state.runVisualPreview();
  pending.reject("Obsolete error");
  await old;
  expect(state.visualError).toBeNull();
  expect(state.visualPreview).toEqual(result("Fresh"));
  state.clearPreviews();
  preview.mockRejectedValueOnce("Current error");
  await state.runVisualPreview();
  expect(state.visualError).toBe("Current error");
  expect(state.visualLoading).toBe(false);
  const ocr = deferred<RoiPreviewResult>();
  preview.mockReturnValueOnce(ocr.promise);
  const read = state.runOcr();
  const calls = preview.mock.calls.length;
  await state.runOcr();
  expect(preview).toHaveBeenCalledTimes(calls);
  ocr.resolve(result("Read"));
  await read;
  state.frames.push(frame("two"));
  const verification = deferred<RoiPreviewResult>();
  preview.mockReturnValueOnce(verification.promise);
  const verify = state.verifyAll();
  const before = preview.mock.calls.length;
  await state.verifyAll();
  expect(preview).toHaveBeenCalledTimes(before);
  verification.resolve(result("Verified"));
  await verify;
  expect(state.verifyResults).toHaveLength(2);
});

test("ROI anchoring falls back to current frame and editing without a frame preserves geometry", () => {
  state.setRoiAnchor(0, "bottom_center");
  expect(state.activeRoi?.geometry.mode).toBe("stretch");
  state.updateRoiRect(0, { x: 0.2, y: 0.2, width: 0.4, height: 0.4 });
  expect(state.activeRoi?.geometry.mode).toBe("stretch");
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  state.setRoiAnchor(0, "bottom_center");
  expect(state.activeRoi?.geometry).toMatchObject({ mode: "anchored", anchor: "bottom_center" });
  state.setRoiAnchor(0, null);
  expect(state.activeRoi?.geometry).not.toHaveProperty("anchor");
  state.addRoi();
  state.selectRoi(0);
  state.deleteRoi(1);
  expect(state.activeRoiIdx).toBe(0);
  state.removeFrame("missing");
  expect(state.frames).toHaveLength(1);
  state.removeFrame("one");
  expect(state.activeFrameId).toBeNull();
});

test("frame loading generates bounded thumbnails, retains selection and rejects excessive or invalid images", async () => {
  let imageCount = 0,
    failAt = 0;
  vi.stubGlobal(
    "Image",
    class {
      width = 1920;
      height = 1080;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(_value: string) {
        const fail = ++imageCount === failAt;
        Promise.resolve().then(() => (fail ? this.onerror?.() : this.onload?.()));
      }
    },
  );
  const drawImage = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage } as never);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:image/png;base64,cG5n");
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue({ blob: async () => new Blob(["png"]) }));
  URL.createObjectURL = vi.fn().mockReturnValue("blob:thumb");
  const load = vi.spyOn(commands, "devLoadImageFile").mockResolvedValue("png");
  await state.addFramesFromFiles(["first.png"]);
  expect(state.frames[0]).toMatchObject({
    width: 1920,
    height: 1080,

    originLabel: "first.png",
  });
  expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0, 320, 180);
  const selected = state.activeFrameId;
  load.mockResolvedValue("second");
  await state.addFramesFromFiles(["C:\\images\\second.png"]);
  expect(state.activeFrameId).toBe(selected);
  expect(state.frames[1]).toMatchObject({ originLabel: "second.png" });
  await state.addFramesFromFiles([]);
  expect(state.frames).toHaveLength(2);
  failAt = imageCount + 1;
  await expect(state.addFramesFromFiles(["invalid.png"])).rejects.toThrow("Failed to decode image");
  failAt = imageCount + 2;
  await expect(state.addFramesFromFiles(["invalid.png"])).rejects.toThrow("decode failed");
  failAt = imageCount + 3;
  await expect(state.addFramesFromFiles(["staged.png", "invalid.png"])).rejects.toThrow(
    "Failed to decode image",
  );
  expect(URL.revokeObjectURL).toHaveBeenCalledExactlyOnceWith("blob:thumb");
  failAt = 0;
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(null);
  await expect(state.addFramesFromFiles(["no-canvas.png"])).rejects.toThrow(
    "Canvas 2D context unavailable",
  );
  load.mockClear();
  await expect(
    state.addFramesFromFiles(Array.from({ length: 33 }, () => "overflow.png")),
  ).rejects.toThrow("Możesz dodać najwyżej 32 zrzuty");
  expect(load).not.toHaveBeenCalled();
  expect(state.frames).toHaveLength(2);
});

test("excluded colours are edited and sampled like signals", () => {
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  state.addExcludedColor(0);
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.toggleSignalDetection(0);
  state.addExcludedColor(0);
  state.addExcludedColor(0);
  expect(state.activeRoiPreset?.signal_detection?.exclude).toEqual([
    { color: [128, 128, 128], tolerance: 8 },
    { color: [128, 128, 128], tolerance: 8 },
  ]);
  expect(state.beginSignalSampling(0, 1, "signal_exclude")).toBe(true);
  expect(state.signalSampling?.label).toBe("Kolor wykluczony 2");
  const token = state.signalSampling!.token;
  expect(state.applySignalSample(token, [200, 210, 220], { tolerance: 6 })).toBe(true);
  expect(state.activeRoiPreset?.signal_detection?.exclude?.[1]).toEqual({
    color: [200, 210, 220],
    tolerance: 6,
  });
  expect(state.recentSample).toMatchObject({ list: "signal_exclude", signalIdx: 1 });
  state.removeExcludedColor(0, 0);
  expect(state.activeRoiPreset?.signal_detection?.exclude).toEqual([
    { color: [200, 210, 220], tolerance: 6 },
  ]);
  state.removeExcludedColor(0, 0);
  // An empty exclusion list is not written, so the preset stays legacy.
  expect(state.roiPresets[0].signal_detection).not.toHaveProperty("exclude");
});

test("a % ROI floor refreshes the legacy pixel floor on save", () => {
  state.toggleSignalDetection(0);
  state.updateSignalConfig(0, (cfg) => ({ ...cfg, min_ratio: 0.001 }));
  // No frame yet: the pixel floor stays as it was.
  expect(state.roiPresets[0].signal_detection?.min_signal_pixels).toBe(32);
  state.frames = [frame("one")];
  state.activeFrameId = "one";
  // 1920 × (0.3 × 1080) = 622 080 px; 0.1% of it, rounded up.
  expect(state.roiPresets[0].signal_detection).toMatchObject({
    min_ratio: 0.001,
    min_signal_pixels: 623,
  });
  // The editor's own model is left alone; only the saved view is synced.
  expect(state.activeRoi?.signal_detection?.min_signal_pixels).toBe(32);
});

test("a tuning suggestion sets the floor and only the suggested ceilings", () => {
  state.applyMaskTuning(0, { floorRatio: 0.01, ceilings: [] });
  expect(state.activeRoi?.signal_detection).toBeNull();
  state.toggleSignalDetection(0);
  state.addSignal(0);
  state.addSignal(0);
  state.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    signals: cfg.signals?.map((s, i) => (i === 0 ? { ...s, max_ratio: 0.9 } : s)),
  }));
  state.applyMaskTuning(0, { floorRatio: null, ceilings: [{ signal: 1, ratio: 0.5 }] });
  expect(state.activeRoi?.signal_detection?.min_ratio).toBeUndefined();
  state.applyMaskTuning(0, { floorRatio: 0.0123456789, ceilings: [{ signal: 1, ratio: 0.5 }] });
  expect(state.activeRoi?.signal_detection).toMatchObject({
    min_ratio: 0.01235,
    signals: [{ max_ratio: 0.9 }, { max_ratio: 0.5 }],
  });
});

test("frame labels follow their frames and keep verify diagnostics", async () => {
  state.frames = [frame("one"), frame("two")];
  state.activeFrameId = "one";
  state.setFrameLabel("one", "text");
  state.setFrameLabel("two", "no_text");
  state.setFrameLabel("two", "text");
  expect(state.frameLabels).toEqual({ one: "text", two: "text" });
  state.setFrameLabel("one", null);
  expect(state.frameLabels).toEqual({ two: "text" });
  state.removeFrame("two");
  expect(state.frameLabels).toEqual({});
  state.removeFrame("missing");

  state.frames = [frame("one"), frame("two")];
  const diagnostics = {
    union: 4,
    excluded: 1,
    total: 100,
    floor: 2,
    ceilings: [null],
    verdict: { kind: "pass" as const },
  };
  vi.spyOn(commands, "devRoiPreviewFromImage").mockResolvedValue({
    ...result("Hi"),
    signal_pixel_counts: [4],
    signal_diagnostics: diagnostics,
  } as never);
  await state.verifyAll();
  expect(state.verifyResults?.[0]).toMatchObject({
    signalDiagnostics: diagnostics,
    signalPixelCounts: [4],
  });
  state.setShowSignalMask(true);
  expect(state.showSignalMask).toBe(true);
  state.setFrameLabel("one", "text");
  state.destroy();
  expect(state.frameLabels).toEqual({});
});

test("preview slider takes its before image from the submitted frame, not the backend", async () => {
  const editor = new PresetEditorState();
  try {
    expect(editor.visualBeforeAfter).toBeNull();
    editor.visualPreview = {
      after_png: null,
      recognized: [],
      rejected_reason: null,
      rejected_text: "signal-mask dropped",
      rejected_confidence: null,
      ocr_error: null,
      appearance_rejected: [],
      signal_blocked: true,
      signal_pixel_count: 0,
      signal_pixel_counts: [],
      signal_diagnostics: null,
    };
    expect(editor.visualBeforeAfter).toBeNull();
    editor.visualPreviewFrame = "frame";
    // A blocked frame never reached preprocessing: both sides show the frame.
    expect(editor.visualBeforeAfter).toEqual({ before: "frame", after: "frame" });
    editor.visualPreview = { ...editor.visualPreview, after_png: "after", signal_blocked: false };
    expect(editor.visualBeforeAfter).toEqual({ before: "frame", after: "after" });
    editor.clearPreviews();
    expect(editor.visualPreviewFrame).toBeNull();
    expect(editor.visualBeforeAfter).toBeNull();
  } finally {
    editor.destroy();
  }
});

test("OCR only displays a result for the current region and frame", async () => {
  state.frames = [frame("first"), frame("second")];
  state.setActiveFrame("first");
  const slow = deferred<RoiPreviewResult>();
  const command = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockReturnValueOnce(slow.promise)
    .mockResolvedValueOnce(result("Second"));
  const stale = state.runOcr();
  expect(state.ocrLoading).toBe(true);
  state.setActiveFrame("second");
  expect(state.ocrLoading).toBe(false);
  await state.runOcr();
  slow.resolve(result("First"));
  await stale;
  expect(command).toHaveBeenCalledTimes(2);
  expect(state.ocrResult).toEqual(result("Second"));
  state.updateRoiRect(0, { x: 0.1, y: 0.6, width: 0.8, height: 0.3 });
  expect(state.ocrResult).toBeNull();
});

test.each([
  "signal",
  "signal_exclude",
  "speaker_keep",
  "speaker_drop",
  "appearance_ink",
  "appearance_background",
] as const)("sampling adds a colour to %s only when a pixel is picked", (list) => {
  state.frames = [frame("one"), frame("two")];
  state.setActiveFrame("one");
  expect(state.beginColorAppend(0, list)).toBe(false);
  state.toggleSignalDetection(0);
  state.toggleSpeakerLineColor(0);
  state.toggleLineAppearance(0);
  state.toggleAppearanceCondition(0, "background", true);
  const colors = () => {
    const roi = state.activeRoiPreset!;
    return {
      signal: roi.signal_detection?.signals,
      signal_exclude: roi.signal_detection?.exclude,
      speaker_keep: roi.speaker_label?.line_color?.keep,
      speaker_drop: roi.speaker_label?.line_color?.drop,
      appearance_ink: roi.line_appearance?.ink?.colors,
      appearance_background: roi.line_appearance?.background?.colors,
    };
  };
  const before = colors();

  for (const interrupt of [
    () => state.cancelSignalSampling(),
    () => state.setActiveFrame("two"),
    () => state.selectRoi(0),
  ]) {
    expect(state.beginColorAppend(0, list)).toBe(true);
    const token = state.signalSampling!.token;
    interrupt();
    expect(state.applySignalSample(token, [1, 2, 3])).toBe(false);
    expect(colors()).toEqual(before);
  }

  expect(state.beginColorAppend(0, list)).toBe(true);
  expect(state.applySignalSample(state.signalSampling!.token, [1, 2, 3])).toBe(true);
  const after = colors();
  expect(after[list]).toHaveLength((before[list]?.length ?? 0) + 1);
  expect(after[list]!.at(-1)!.color).toEqual([1, 2, 3]);
  expect({ ...after, [list]: before[list] }).toEqual(before);
});

test("sampling refuses a full colour list", () => {
  state.frames = [frame("one")];
  state.setActiveFrame("one");
  state.toggleSpeakerLineColor(0);
  for (let i = 0; i < 8; i++) state.addSpeakerColor(0, i % 2 ? "keep" : "drop");
  expect(state.beginColorAppend(0, "speaker_keep")).toBe(false);
  state.toggleLineAppearance(0);
  for (let i = 0; i < 8; i++) state.addAppearanceColor(0, "ink");
  expect(state.beginColorAppend(0, "appearance_ink")).toBe(false);
});

test("the mask minimum is half of what the current screenshot measures", async () => {
  const measured = (union: number, counts: number[]) =>
    ({
      ...result(""),
      signal_pixel_counts: counts,
      signal_diagnostics: {
        union,
        variants: [],
        excluded: 0,
        total: 1000,
        floor: 32,
        ceilings: counts.map(() => null),
        verdict: { kind: "pass" },
      },
    }) as RoiPreviewResult;
  const command = vi.spyOn(commands, "devRoiPreviewFromImage");
  const mask = () => state.activeRoi!.signal_detection!;
  expect(await state.setMaskFloorFromFrame()).toBe(false);
  state.frames = [frame("one")];
  state.setActiveFrame("one");
  expect(await state.setMaskFloorFromFrame()).toBe(false);

  state.toggleSignalDetection(0);
  state.addSignal(0);
  state.addSignal(0);
  // The preview of the edited mask runs before the minimum is read.
  command.mockResolvedValueOnce(measured(100, [80, 20]));
  expect(await state.setMaskFloorFromFrame()).toBe(true);
  expect(mask().min_ratio).toBe(0.05);

  state.updateSignalConfig(0, (cfg) => ({ ...cfg, combinator: "all" }));
  command.mockResolvedValueOnce(measured(100, [80, 20]));
  expect(await state.setMaskFloorFromFrame()).toBe(true);
  expect(mask().min_ratio).toBe(0.01);

  command.mockResolvedValueOnce(measured(0, [0, 0]));
  expect(await state.setMaskFloorFromFrame()).toBe(false);
  expect(mask().min_ratio).toBe(0.01);

  // One variant at a time, each condition from its own colours.
  state.updateSignalConfig(0, (cfg) => ({
    ...cfg,
    variants: [
      { terms: [{ signals: [0], min_ratio: 0.2 }] },
      {
        terms: [
          { signals: [0], min_ratio: 0.2 },
          { signals: [1], min_ratio: 0.2, max_ratio: 0.005 },
        ],
      },
    ],
  }));
  const withVariants = (text: number) => {
    const preview = measured(100, [80, text]);
    const term = (count: number) => ({ count, floor: 200, ceiling: null });
    preview.signal_diagnostics!.variants = [
      { holds: false, terms: [term(80)] },
      { holds: false, terms: [term(80), term(text)] },
    ];
    return preview;
  };
  command.mockResolvedValueOnce(withVariants(0));
  expect(await state.setMaskFloorFromFrame(1)).toBe(false);
  command.mockResolvedValueOnce(withVariants(20));
  state.setActiveFrame("one");
  state.updateSignalConfig(0, (cfg) => ({ ...cfg, min_signal_pixels: 33 }));
  expect(await state.setMaskFloorFromFrame(1)).toBe(true);
  expect(mask().variants!.map((v) => v.terms.map((t) => t.min_ratio))).toEqual([
    [0.2],
    // Never above the condition's own maximum.
    [0.04, 0.005],
  ]);
  expect(mask().min_ratio).toBe(0.005);
  state.updateSignalConfig(0, (cfg) => ({ ...cfg, variants: [] }));

  // An edit made while measuring wins over the stale measurement.
  state.addSignal(0);
  const slow = deferred<RoiPreviewResult>();
  command.mockReturnValueOnce(slow.promise);
  const pending = state.setMaskFloorFromFrame();
  state.updateSignalConfig(0, (cfg) => ({ ...cfg, min_ratio: 0.2 }));
  slow.resolve(measured(900, [900, 900, 900]));
  expect(await pending).toBe(false);
  expect(mask().min_ratio).toBe(0.2);
});

test("the screenshot test records each frame's size and line heights for the resolution check", async () => {
  state.frames = [frame("one"), { ...frame("two"), width: 2560, height: 1440 }];
  state.activeFrameId = "one";
  vi.spyOn(commands, "devRoiPreviewFromImage")
    .mockResolvedValueOnce({
      ...result("Hello"),
      recognized: [
        { text: "Hello", appearance: { height_ratio: 0.2 } },
        { text: "?", appearance: null },
      ],
      appearance_rejected: [{ line: { text: "AB 123", appearance: { height_ratio: 0.05 } } }],
    } as never)
    .mockRejectedValueOnce("frame failed");
  await state.verifyAll();
  expect(state.verifyResults?.[0]).toMatchObject({
    frameWidth: 1920,
    frameHeight: 1080,
    lineHeightRatios: [0.2, 0.05],
  });
  expect(state.verifyResults?.[1]).toMatchObject({
    frameWidth: 2560,
    frameHeight: 1440,
    lineHeightRatios: [],
  });
});
