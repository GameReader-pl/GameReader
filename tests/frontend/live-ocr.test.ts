import { beforeEach, expect, test, vi } from "vitest";
import {
  LiveOcrState,
  formatCommandError,
  DEFAULT_SETTINGS,
} from "#lib/components/live-ocr/live-ocr-state.svelte.ts";
import { commands, type Preset, type PreviewResult, type SessionState } from "#lib/bindings.ts";
import { open } from "@tauri-apps/plugin-dialog";
import { deferred } from "./deferred";

vi.mock("@tauri-apps/plugin-dialog");
const preset = { rois: [{ name: "subtitles" }] } as Preset;
const result = (lines: unknown[] = []) => ({ recognized_raw: lines }) as PreviewResult;
beforeEach(() => vi.useFakeTimers());

test.each([
  ["SessionActive", "OCR jest zajęty"],
  ["CaptureUnavailable", "nie jest dostępne"],
  ["EngineNotLoaded", "nie jest załadowany"],
  ["unknown", "unknown"],
  [{ PresetNotFound: "missing" }, "missing"],
  [{ RoiNotFound: { preset_id: "pack", name: "roi" } }, "roi"],
  [{ CaptureFailed: "denied" }, "denied"],
  [{ PipelineFailed: "invalid" }, "invalid"],
  [new Error("failed"), "failed"],
  [null, "null"],
  [42, "42"],
])("OCR errors translate %j", (input, expected) =>
  expect(formatCommandError(input)).toContain(expected),
);

test("loading a preset selects its first ROI and reports dialog or read errors", async () => {
  const state = new LiveOcrState();
  expect(state.roiOptions).toEqual([]);
  expect(state.settings).toEqual(DEFAULT_SETTINGS);
  const id = state.previewId;
  vi.mocked(open).mockResolvedValueOnce(null);
  await state.loadPresetFromFile();
  expect(state.preset).toBeNull();
  vi.mocked(open).mockResolvedValue("C:\\packs\\preset.json");
  const read = vi.spyOn(commands, "readLocalPreset").mockResolvedValue(preset as never);
  await state.loadPresetFromFile();
  expect(state.presetName).toBe("preset.json");
  expect(state.roiName).toBe("subtitles");
  expect(state.roiOptions).toEqual(preset.rois);
  expect(state.previewId).not.toBe(id);
  read.mockResolvedValue({ rois: [] });
  await state.loadPresetFromFile();
  expect(state.roiName).toBe("");
  read.mockRejectedValue("bad file");
  await state.loadPresetFromFile();
  expect(state.preset).toBeNull();
  expect(state.lastError).toBe("bad file");
  vi.mocked(open).mockRejectedValue(new Error("dialog failed"));
  await state.loadPresetFromFile();
  expect(state.lastError).toBe("dialog failed");
});

test("OCR previews gate active sessions, preserve last recognition on skipped frames, and surface failures", async () => {
  const state = new LiveOcrState();
  const preview = vi.spyOn(commands, "devOcrPreview").mockResolvedValue(result() as never);
  await state.runOnce();
  expect(preview).not.toHaveBeenCalled();
  state.preset = preset;
  state.roiName = "subtitles";
  state.sessionActive = true;
  await state.runOnce();
  expect(preview).not.toHaveBeenCalled();
  state.sessionActive = false;
  await state.runOnce();
  expect(state.lastRecognizedStale).toBe(false);
  const lines = [{ text: "Hello", confidence: 0.99 }];
  preview.mockResolvedValueOnce(result(lines) as never);
  await state.runOnce();
  expect(state.lastRecognized).toEqual(lines);
  await state.runOnce();
  expect(state.lastRecognized).toEqual(lines);
  expect(state.lastRecognizedStale).toBe(true);
  preview.mockRejectedValueOnce({ CaptureFailed: "denied" });
  await state.runOnce();
  expect(state.lastError).toContain("denied");
  expect(state.lastResult).toBeNull();
  expect(state.running).toBe(false);
});

test("loop never overlaps slow requests and stops scheduling after disposal", async () => {
  const state = new LiveOcrState();
  state.startLoop();
  expect(state.looping).toBe(false);
  state.preset = preset;
  state.roiName = "subtitles";
  state.captureInterval = 1;
  const pending = deferred<PreviewResult>();
  const preview = vi
    .spyOn(commands, "devOcrPreview")
    .mockReturnValueOnce(pending.promise as never)
    .mockResolvedValue(result() as never);
  const release = vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  state.toggleLoop();
  state.startLoop();
  await vi.advanceTimersByTimeAsync(1000);
  expect(preview).toHaveBeenCalledOnce();
  pending.resolve(result());
  await vi.advanceTimersByTimeAsync(49);
  expect(preview).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(1);
  expect(preview).toHaveBeenCalledTimes(2);
  state.toggleLoop();
  await vi.advanceTimersByTimeAsync(500);
  expect(preview).toHaveBeenCalledTimes(2);
  state.startLoop();
  state.dispose();
  await vi.advanceTimersByTimeAsync(500);
  expect(state.looping).toBe(false);
  expect(release).toHaveBeenCalledOnce();
});

test("session refresh treats missing or failed state as inactive", async () => {
  const state = new LiveOcrState();
  const get = vi
    .spyOn(commands, "getSessionState")
    .mockResolvedValue({ status: "Listening" } as SessionState);
  await state.refreshSessionState();
  expect(state.sessionActive).toBe(true);
  get.mockResolvedValue(null);
  await state.refreshSessionState();
  expect(state.sessionActive).toBe(false);
  get.mockRejectedValue(new Error("offline"));
  await state.refreshSessionState();
  expect(state.sessionActive).toBe(false);
});
