import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { commands } from "#lib/bindings.ts";
import type {
  CaptureTarget,
  OcrSettings,
  Preset,
  PreviewLine,
  PreviewResult,
  RoiPreset,
} from "#lib/bindings.ts";
import { liveOcrHistory, type OcrHistory } from "./live-ocr-history.svelte";

/**
 * Turn a thrown Tauri command error into a readable message. Command errors
 * come back as the serialized error enum: unit variants are plain strings
 * (e.g. `"SessionActive"`) while data variants are single-key objects
 * (e.g. `{ CaptureFailed: "..." }`). `String(e)` on the latter yields the
 * useless `"[object Object]"`, so mirror the Rust `Display` impl here.
 */
export function formatCommandError(e: unknown): string {
  if (typeof e === "string") {
    switch (e) {
      case "SessionActive":
        return "OCR jest zajęty. Zatrzymaj sesję, aby użyć podglądu.";
      case "CaptureUnavailable":
        return "Przechwytywanie ekranu nie jest dostępne na tej platformie.";
      case "EngineNotLoaded":
        return "Silnik OCR nie jest załadowany.";
      default:
        return e;
    }
  }
  if (e && typeof e === "object") {
    if ("PresetNotFound" in e) return `Nie znaleziono presetu \`${String(e.PresetNotFound)}\`.`;
    if ("RoiNotFound" in e) {
      const r = e.RoiNotFound as { preset_id: string; name: string };
      return `Preset \`${r.preset_id}\` nie ma ROI o nazwie \`${r.name}\`.`;
    }
    if ("CaptureFailed" in e)
      return `Przechwytywanie ekranu nie powiodło się: ${String(e.CaptureFailed)}`;
    if ("PipelineFailed" in e) return `Pipeline OCR zawiódł: ${String(e.PipelineFailed)}`;
    if (e instanceof Error) return e.message;
  }
  return String(e);
}

export const DEFAULT_SETTINGS: OcrSettings = {
  capture_interval: 250,
  confidence_threshold: 0.85,
  min_text_length: 2,
  emission_similarity: 0.85,
  stable_frames: 0,
};

export class LiveOcrState {
  /** The loaded preset body (from a `preset.json` file on disk). */
  preset = $state<Preset | null>(null);
  presetName = $state<string>("");
  roiName = $state<string>("");
  captureTarget = $state<CaptureTarget>({ kind: "primary" });
  /** Stable id for the pipeline cache, regenerated each time a preset is
   * (re)loaded — `preset.json` no longer carries its own id. */
  previewId = $state<string>(crypto.randomUUID());

  captureInterval = $state(250);
  confidenceThreshold = $state(0.85);
  minTextLength = $state(2);
  emissionSimilarity = $state(0.85);
  stableFrames = $state(0);

  looping = $state(false);
  running = $state(false);
  lastResult = $state<PreviewResult | null>(null);
  lastError = $state<string | null>(null);
  /** Frames read successfully since the page opened. */
  frames = $state(0);

  /** Last frame that actually recognized text (raw, pre-dedup). Persisted so
   * the operator keeps seeing the last detection even when a tick is dropped
   * by the pHash / dedup gate. `stale` is true when the current tick produced
   * nothing new and this is carried over from an earlier frame. */
  lastRecognized = $state<PreviewLine[]>([]);
  lastRecognizedStale = $state(false);

  sessionActive = $state(false);
  #loopTimer: ReturnType<typeof setTimeout> | null = null;

  /** The last 100 preview decisions, kept for the app run. */
  readonly history: OcrHistory;

  constructor(history: OcrHistory = liveOcrHistory) {
    this.history = history;
  }

  get roiOptions() {
    return this.preset?.rois ?? [];
  }

  /** The selected ROI's preset body, for wording that needs its config. */
  get currentRoi(): RoiPreset | null {
    return this.roiOptions.find((r) => r.name === this.roiName) ?? null;
  }

  get settings(): OcrSettings {
    return {
      capture_interval: this.captureInterval,
      confidence_threshold: this.confidenceThreshold,
      min_text_length: this.minTextLength,
      emission_similarity: this.emissionSimilarity,
      stable_frames: this.stableFrames,
    };
  }

  /** Prompt for a `preset.json` and load it into `preset`. */
  async loadPresetFromFile(): Promise<void> {
    let selected: string | null;
    try {
      selected = (await openFileDialog({
        multiple: false,
        filters: [{ name: "Preset", extensions: ["json"] }],
      })) as string | null;
    } catch (e) {
      this.lastError = formatCommandError(e);
      return;
    }
    if (!selected) return;
    try {
      const preset = await commands.readLocalPreset(selected);
      this.preset = preset;
      this.presetName = selected.split(/[/\\]/).pop() ?? selected;
      this.previewId = crypto.randomUUID();
      this.roiName = preset.rois.length > 0 ? preset.rois[0].name : "";
    } catch (e) {
      this.lastError = formatCommandError(e);
      this.preset = null;
    }
  }

  async refreshSessionState(): Promise<void> {
    try {
      const state = await commands.getSessionState();
      this.sessionActive = state?.status === "Listening";
    } catch {
      this.sessionActive = false;
    }
  }

  async runOnce(): Promise<void> {
    if (this.sessionActive || !this.preset || !this.roiName) return;
    this.running = true;
    this.lastError = null;
    try {
      const result = await commands.devOcrPreview(
        this.preset,
        this.previewId,
        this.roiName,
        this.settings,
        this.captureTarget,
      );
      this.lastResult = result;
      this.frames += 1;
      this.history.record(result, {
        presetName: this.presetName,
        roiName: this.roiName,
        settings: this.settings,
      });
      // Persist the last frame that actually read text. When this tick was
      // dropped by a gate (empty `recognized_raw`), keep the previous lines
      // and mark them stale so the operator still sees the last detection.
      if (result.recognized_raw.length > 0) {
        this.lastRecognized = result.recognized_raw;
        this.lastRecognizedStale = false;
      } else if (this.lastRecognized.length > 0) {
        this.lastRecognizedStale = true;
      }
    } catch (e) {
      this.lastError = formatCommandError(e);
      this.lastResult = null;
    } finally {
      this.running = false;
    }
  }

  /** Self-scheduling loop: runs a tick, then waits `captureInterval` before the
   * next one. Uses `setTimeout` chaining (not `setInterval`) so a slow tick
   * never overlaps the next — mirrors the real session's capture cadence. */
  #scheduleTick(): void {
    this.#loopTimer = setTimeout(
      () => {
        void (async () => {
          if (!this.looping) return;
          await this.runOnce();
          if (this.looping) this.#scheduleTick();
        })();
      },
      Math.max(this.captureInterval, 50),
    );
  }

  startLoop(): void {
    if (this.looping) return;
    if (this.sessionActive || !this.preset || !this.roiName) return;
    this.looping = true;
    void (async () => {
      await this.runOnce();
      if (this.looping) this.#scheduleTick();
    })();
  }

  stopLoop(): void {
    this.looping = false;
    if (this.#loopTimer) {
      clearTimeout(this.#loopTimer);
      this.#loopTimer = null;
    }
  }

  toggleLoop(): void {
    if (this.looping) this.stopLoop();
    else this.startLoop();
  }

  dispose(): void {
    this.stopLoop();
    // Free the MNN engines + preview pipeline cache when leaving the page —
    // their session arenas otherwise stay resident until a session stop.
    // Fire-and-forget; the backend no-ops if a session is running.
    void commands.devReleaseOcrResources().catch(() => {});
  }
}
