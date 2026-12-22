import { untrack } from "svelte";
import { clearFrameBufferCache } from "./frame-buffer";
import { commands } from "#lib/bindings.ts";
import type {
  CaptureTarget_Deserialize as CaptureTarget,
  CenterLineBand,
  LineAppearance,
  LineMeasurement,
  MultiLineTracking,
  OcrSettings,
  PreprocessingStep,
  Preset,
  RoiAnchor,
  RoiPreset,
  RoiPreviewResult,
  SignalDiagnostics,
  SpeakerLabel,
  SpeakerLabelPattern,
  SpeakerLineColor,
  SubtitleDetectionConfig,
  SubtitleSignal,
  UiScale,
} from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import {
  blankEditorRoi,
  fromPreset,
  toPreset,
  MULTI_LINE_DEFAULTS,
  type EditorRoi,
} from "./editor-roi";
import { RoiHistory, type RoiSnapshot } from "./roi-history.svelte";
import { UI_SCALE, anchoredGeometry, isAnchored, storedUiScale } from "./roi-geometry";
import { moveItem, newPipelineStep, wrapSteps } from "./pipeline-model";
import { defaultStep, type StepKind } from "./preprocessing-catalog";
import { copySignal, withLegacyFloor } from "./signal-detection-model";
import {
  copyVariants,
  hasVariants,
  removeSignalFromVariants,
  withVariantLegacyFloor,
} from "./mask-variants";
import { withSample, type SignalFit } from "./signal-fit";
import { floorFromFrame, variantFloorsFromFrame, type TuningSuggestion } from "./mask-tuning";
import {
  defaultLineAppearance,
  learnFromLine,
  LEARN_BACKGROUND_TOLERANCE,
  LEARN_INK_TOLERANCE,
  MAX_APPEARANCE_COLORS,
  type AppearanceColorList,
} from "./line-appearance";
import {
  defaultLineColor,
  legacySpeakerLabel,
  MAX_CUSTOM_PATTERNS,
  MAX_LINE_COLORS,
  NAME_PLACEHOLDER,
} from "./speaker-label";

/** Which colour list a sampling session writes to: the signal mask's colours
 *  or excluded colours, the speaker-label rule's dialogue (`keep`) / name
 *  (`drop`) colours, or the line-appearance check's text / background
 *  colours. */
export type SamplingList =
  | "signal"
  | "signal_exclude"
  | "speaker_keep"
  | "speaker_drop"
  | "appearance_ink"
  | "appearance_background";

/** Speaker-label colour list names, as they appear on `SpeakerLineColor`. */
export type SpeakerColorList = "keep" | "drop";

const SAMPLING_LABEL: Record<SamplingList, string> = {
  signal: "Kolor",
  signal_exclude: "Kolor wykluczony",
  speaker_keep: "Kolor kwestii",
  speaker_drop: "Kolor imienia",
  appearance_ink: "Kolor liter",
  appearance_background: "Kolor tła",
};

/** The colours of one list, or `null` when the rule that owns it is off. */
function samplingSignals(roi: EditorRoi | undefined, list: SamplingList): SubtitleSignal[] | null {
  if (!roi) return null;
  if (list === "signal" || list === "signal_exclude") {
    const mask = roi.signal_detection;
    if (!mask) return null;
    return (list === "signal" ? mask.signals : mask.exclude) ?? [];
  }
  if (list === "appearance_ink" || list === "appearance_background") {
    const appearance = roi.line_appearance;
    const rule = list === "appearance_ink" ? appearance?.ink : appearance?.background;
    return rule ? (rule.colors ?? []) : null;
  }
  const color = roi.speaker_label?.line_color;
  if (!color) return null;
  return (list === "speaker_keep" ? color.keep : color.drop) ?? [];
}

/** What a colour added to `list` starts as, typed by hand or sampled. */
function newColor(list: SamplingList): SubtitleSignal {
  switch (list) {
    case "signal":
      return { color: [255, 255, 255], tolerance: 16 };
    case "signal_exclude":
      return { color: [128, 128, 128], tolerance: 8 };
    // Dialogue defaults to white text; a name colour has no sensible
    // default, so it starts as a neutral grey for the author to sample.
    case "speaker_keep":
      return { color: [255, 255, 255], tolerance: 50 };
    case "speaker_drop":
      return { color: [128, 128, 128], tolerance: 50 };
    case "appearance_ink":
      return { color: [255, 255, 255], tolerance: LEARN_INK_TOLERANCE };
    case "appearance_background":
      return { color: [0, 0, 0], tolerance: LEARN_BACKGROUND_TOLERANCE };
  }
}

/** Whether `list` already holds as many colours as its rule allows. */
function listIsFull(roi: EditorRoi, list: SamplingList): boolean {
  const count = (l: SamplingList) => samplingSignals(roi, l)?.length ?? 0;
  switch (list) {
    case "signal":
    case "signal_exclude":
      return false;
    case "speaker_keep":
    case "speaker_drop":
      return count("speaker_keep") + count("speaker_drop") >= MAX_LINE_COLORS;
    case "appearance_ink":
    case "appearance_background":
      return count(list) >= MAX_APPEARANCE_COLORS;
  }
}

function withSamplingSignals(
  roi: EditorRoi,
  list: SamplingList,
  signals: SubtitleSignal[],
): EditorRoi {
  if (list === "signal" || list === "signal_exclude") {
    const key = list === "signal" ? "signals" : "exclude";
    return roi.signal_detection
      ? { ...roi, signal_detection: { ...roi.signal_detection, [key]: signals } }
      : roi;
  }
  if (list === "appearance_ink" || list === "appearance_background") {
    const appearance = roi.line_appearance;
    const key = list === "appearance_ink" ? "ink" : "background";
    const rule = appearance?.[key];
    return appearance && rule
      ? { ...roi, line_appearance: { ...appearance, [key]: { ...rule, colors: signals } } }
      : roi;
  }
  const label = roi.speaker_label;
  if (!label?.line_color) return roi;
  const key = list === "speaker_keep" ? "keep" : "drop";
  return {
    ...roi,
    speaker_label: { ...label, line_color: { ...label.line_color, [key]: signals } },
  };
}

function unwrap<T>(value: T): T {
  return $state.snapshot(value) as T;
}

/** TS mirror of `CenterLineBand::centered` — a band of `width` on the ROI's
 *  horizontal centre, the common case for screen-centred subtitles. */
function centeredBand(width: number): CenterLineBand {
  return { start_ratio: (1 - width) / 2, width_ratio: width, enabled: true };
}

/** A new band covers 45–55% of the area, mirroring `CenterLineBand::default`:
 *  a narrow start the author widens to where the subtitles are. */
const NEW_BAND_WIDTH = 0.1;

// Every frame keeps its full-resolution base64 PNG resident (verifyAll needs
// it per-frame — see AGENTS.md's "memory invariant"), so this cap bounds the
// renderer's high-water mark directly: budget roughly 1.5–4 MB per 1080p frame
// once base64 expansion is counted, i.e. up to ~130 MB at a full set. Raised
// to 32 so a preset can be verified against a wide spread of scenes in one
// pass, which is what the workbench is for; if the renderer starts hurting,
// this constant is the single knob.
export const MAX_FRAMES = 32;

export type Frame = {
  id: string;
  originLabel: string;
  base64: string;
  thumbBlobUrl: string;
  width: number;
  height: number;
};

/** The author's answer to "does this frame show a subtitle in the ROI?". */
export type FrameLabel = "text" | "no_text";

export type VerifyResult = {
  frameId: string;
  originLabel: string;
  thumbBlobUrl: string;
  signalBlocked: boolean;
  signalPixelCount: number;
  /** Full mask account, `null` when the ROI has no mask or the run failed. */
  signalDiagnostics: SignalDiagnostics | null;
  /** Matching pixels per signal (excluded colours removed). */
  signalPixelCounts: number[];
  recognizedCount: number;
  /** The text a session would look up, one entry per line. */
  recognizedText: string[];
  /** Which rule removed the text, when one did. */
  rejectedReason: RoiPreviewResult["rejected_reason"];
  /** Whether the line-appearance check removed at least one line. */
  appearanceRejected: boolean;
  totalMs: number;
  ocrError?: string | null;
  /** The screenshot's size, for comparing results across resolutions. */
  frameWidth?: number;
  frameHeight?: number;
  /**
   * Heights of the lines found, read or removed by the appearance check, as
   * shares of the area's crop height.
   */
  lineHeightRatios?: number[];
};

/**
 * One screenshot-sampling session. `token` invalidates a late pointer pick
 * from a sampler that mounted for an earlier target; `expectedSignal` is the
 * target signal at activation (`expectedColor` / `expectedTolerance` are its
 * colour and tolerance, for display) and is re-checked before writing, so a signal list mutation that slipped past
 * cancellation can never repaint a different signal.
 */
export type SignalSamplingTarget = {
  token: number;
  frameId: string;
  roiIdx: number;
  /** The colour list the sample is written to. */
  list: SamplingList;
  signalIdx: number;
  signalNumber: number;
  /** The sample adds a new colour at `signalIdx` instead of replacing one. */
  append: boolean;
  /** Human-readable target, e.g. `Kolor 2` or `Kolor kwestii 1`. */
  label: string;
  expectedColor: [number, number, number];
  expectedTolerance: number;
  /** The whole target signal, colour model included, at activation. */
  expectedSignal: SubtitleSignal;
};

/** The colour a sampling session just wrote, shown briefly on its row. */
export type RecentSample = {
  roiIdx: number;
  list: SamplingList;
  signalIdx: number;
  color: [number, number, number];
  tolerance: number;
};

/**
 * A signal (colour model and outline included) the author is adjusting right
 * now. While set, the canvas highlights the pixels of that ROI on the active
 * frame that count for it.
 */
export type MatchPreview = {
  roiIdx: number;
  signal: SubtitleSignal;
};

/** Same colour, tolerance, colour model and outline (ceiling ignored). */
function sameSignal(a: SubtitleSignal, b: SubtitleSignal): boolean {
  const key = (s: SubtitleSignal) =>
    JSON.stringify([
      s.color,
      s.tolerance,
      s.tolerance_rgb ?? null,
      s.hsv ?? null,
      s.outline ?? null,
    ]);
  return key(a) === key(b);
}

/** How long the "saved from the frame" confirmation stays on the row. */
export const RECENT_SAMPLE_MS = 3000;

const DEFAULT_OCR_SETTINGS: OcrSettings = {
  capture_interval: 250,
  confidence_threshold: 0.85,
  min_text_length: 2,
  emission_similarity: 0.85,
  stable_frames: 0,
};

export const DEFAULT_PREVIEW_DEBOUNCE_MS = 250;

const THUMB_MAX_EDGE = 320;

function uid(): string {
  return crypto.randomUUID();
}

async function base64ToThumbBlob(b64: string): Promise<Blob> {
  const res = await fetch(`data:image/png;base64,${b64}`);
  return await res.blob();
}

function loadImageDimensions(b64: string): Promise<{ width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve({ width: img.width, height: img.height });
    img.onerror = () => reject(new Error("Failed to decode image"));
    img.src = `data:image/png;base64,${b64}`;
  });
}

function makeThumbFromImg(img: HTMLImageElement, maxEdge = THUMB_MAX_EDGE): string {
  const scale = Math.min(1, maxEdge / Math.max(img.width, img.height));
  const w = Math.max(1, Math.round(img.width * scale));
  const h = Math.max(1, Math.round(img.height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D context unavailable");
  ctx.drawImage(img, 0, 0, w, h);
  return canvas.toDataURL("image/png");
}

/** Where subtitles usually are; the author draws the real area over it. */
const STARTING_RECT = { x: 0, y: 0.7, width: 1, height: 0.3 };

export class PresetEditorState {
  frames = $state<Frame[]>([]);
  activeFrameId = $state<string | null>(null);
  activeFrame = $derived(this.frames.find((f) => f.id === this.activeFrameId) ?? null);

  rois = $state<EditorRoi[]>([blankEditorRoi("napisy", { ...STARTING_RECT })]);
  activeRoiIdx = $state(0);

  /** The active area is still the placeholder a new preset starts with. */
  get areaUnplaced(): boolean {
    const roi = this.activeRoi;
    return (
      roi !== null &&
      !isAnchored(roi.geometry) &&
      (["x", "y", "width", "height"] as const).every((key) => roi.rect[key] === STARTING_RECT[key])
    );
  }

  /** RoiPreset view of every ROI (rect + name) for the canvas overlay. */
  roisForCanvas = $derived<RoiPreset[]>(this.rois.map(toPreset));

  // When set, the visual preview runs only the enabled steps up to and
  // including this pipeline index (intermediate "preview to here").
  previewUpToIndex = $state<number | null>(null);

  // Visual-only preview (before/after + signal-mask diagnostics). Auto-runs
  // after every ROI/pipeline mutation. No OCR.
  visualPreview = $state<RoiPreviewResult | null>(null);
  // The frame `visualPreview` was computed from. The backend does not echo
  // the unmodified frame back, so the "before" side comes from here.
  visualPreviewFrame = $state<string | null>(null);
  // Cache key of the inputs `visualPreview` was computed from.
  #visualKey: string | null = null;
  visualLoading = $state(false);
  visualError = $state<string | null>(null);

  // Screenshot colour sampling for one signal. It is deliberately transient:
  // any mutation of the frame, ROI or signal list ends the session, and the
  // sampler only writes through `applySignalSample` with its token.
  signalSampling = $state<SignalSamplingTarget | null>(null);
  #samplingToken = 0;
  // Confirmation of the last successful sample; cleared after a few seconds.
  recentSample = $state<RecentSample | null>(null);
  // Live tolerance highlight; set while a tolerance control is hovered,
  // focused or dragged. Purely visual — never saved, never previewed by OCR.
  matchPreview = $state<MatchPreview | null>(null);
  // Paints the active ROI's full mask (every signal, excluded colours in
  // grey) over the frame. View-only, like `matchPreview`.
  showSignalMask = $state(false);
  // Per-frame "subtitle / no subtitle" answers for verify; editor session only.
  frameLabels = $state<Record<string, FrameLabel>>({});
  #recentSampleTimer: ReturnType<typeof setTimeout> | null = null;

  // On-demand OCR result. Only populated when the operator clicks "Odczytaj tekst".
  #ocrResponse = $state<{
    key: string;
    result: RoiPreviewResult | null;
    error: string | null;
  } | null>(null);
  #ocrPendingKey = $state<string | null>(null);
  #ocrSeq = 0;

  #currentOcrKey = $derived.by(() => {
    const frame = this.activeFrame;
    const preset = this.activeRoiPreset;
    return frame && preset ? this.#ocrKey(frame.id, preset) : null;
  });

  get ocrResult(): RoiPreviewResult | null {
    return this.#ocrResponse?.key === this.#currentOcrKey ? this.#ocrResponse.result : null;
  }

  get ocrError(): string | null {
    return this.#ocrResponse?.key === this.#currentOcrKey ? this.#ocrResponse.error : null;
  }

  get ocrLoading(): boolean {
    return this.#ocrPendingKey !== null && this.#ocrPendingKey === this.#currentOcrKey;
  }

  verifyingAll = $state(false);
  verifyProgress = $state<{ done: number; total: number } | null>(null);
  verifyResults = $state<VerifyResult[] | null>(null);
  // Inputs the results were computed from; `null` before the first run.
  #verifiedKey = $state<string | null>(null);

  get #currentVerifyKey(): string {
    return JSON.stringify([this.activeRoiPreset, this.ocrSettings, this.frames.map((f) => f.id)]);
  }

  /** The settings or screenshots changed after the last test. */
  get verifyStale(): boolean {
    return (
      this.verifyResults !== null &&
      this.#verifiedKey !== null &&
      this.#verifiedKey !== this.#currentVerifyKey
    );
  }

  #visualSeq = 0;
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  #visualCache = new Map<string, RoiPreviewResult>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  #ocrCache = new Map<string, RoiPreviewResult>();
  #visualAbort: AbortController | null = null;
  #visualDebounce: ReturnType<typeof setTimeout> | null = null;

  #ocrSettingsOverride: () => OcrSettings | null;

  /**
   * `ocrSettingsOverride` drives the preview's thresholds and multi-line
   * frame→seconds hints. Taken as a getter so a caller passing a `$props()`
   * value keeps it live — reading the prop directly here would capture only
   * its value at construction. The dev editor omits it and falls back to the
   * global settings store; the per-pack ROI editor passes the pack's
   * effective `OcrSettings` so the preview matches what a session actually
   * runs at.
   */
  constructor(ocrSettingsOverride: () => OcrSettings | null = () => null) {
    this.#ocrSettingsOverride = ocrSettingsOverride;
  }

  get ocrSettings(): OcrSettings {
    return this.#ocrSettingsOverride() ?? settingsStore.state?.ocr ?? DEFAULT_OCR_SETTINGS;
  }

  get activeRoi(): EditorRoi | null {
    return this.rois[this.activeRoiIdx] ?? null;
  }

  /** RoiPreset for the active ROI — enabled steps only. */
  get activeRoiPreset(): RoiPreset | null {
    const roi = this.activeRoi;
    return roi ? toPreset(roi) : null;
  }

  /** Number of enabled steps up to and including `previewUpToIndex`. */
  get #previewStepCount(): number | null {
    const roi = this.activeRoi;
    if (!roi || this.previewUpToIndex === null) return null;
    let count = 0;
    for (let i = 0; i <= this.previewUpToIndex && i < roi.pipeline.length; i++) {
      if (roi.pipeline[i].enabled) count++;
    }
    return count;
  }

  // ---- Frame management ----------------------------------------------------

  async addFramesFromFiles(paths: string[]): Promise<void> {
    if (paths.length === 0) return;
    if (this.frames.length + paths.length > MAX_FRAMES) {
      throw new Error(`Możesz dodać najwyżej ${MAX_FRAMES} zrzuty`);
    }

    const images = await Promise.all(paths.map((path) => commands.devLoadImageFile(path)));
    await this.#addImages(
      images.map((base64, index) => ({
        base64,
        label: paths[index].split(/[/\\]/).pop() ?? paths[index],
      })),
    );
  }

  /** Captures a monitor as it is now and adds the picture as a screenshot. */
  async addFrameFromMonitor(target: CaptureTarget, name: string): Promise<void> {
    if (this.frames.length >= MAX_FRAMES) {
      throw new Error(`Możesz dodać najwyżej ${MAX_FRAMES} zrzuty`);
    }
    const base64 = await commands.devCaptureFrameFor(target);
    const time = new Intl.DateTimeFormat("pl-PL", { timeStyle: "medium" }).format(Date.now());
    await this.#addImages([{ base64, label: `${name} · ${time}` }]);
  }

  async #addImages(images: { base64: string; label: string }[]): Promise<void> {
    const newFrames: Frame[] = [];
    try {
      for (const { base64, label } of images) {
        const { width, height } = await loadImageDimensions(base64);
        const thumbImage = await this.#decodeImage(`data:image/png;base64,${base64}`);
        const thumbData = makeThumbFromImg(thumbImage).split(",")[1] ?? "";
        const thumbBlob = await base64ToThumbBlob(thumbData);
        newFrames.push({
          id: uid(),
          originLabel: label,
          base64,
          thumbBlobUrl: URL.createObjectURL(thumbBlob),
          width,
          height,
        });
      }
    } catch (error) {
      for (const frame of newFrames) URL.revokeObjectURL(frame.thumbBlobUrl);
      throw error;
    }

    this.frames = [...this.frames, ...newFrames];
    this.activeFrameId ??= newFrames[0].id;
    this.clearPreviews();
    this.scheduleVisualPreview();
  }

  /** The screenshot deleted last, kept so one wrong click can be undone. */
  removedFrame = $state.raw<{ frame: Frame; index: number; label: FrameLabel | null } | null>(null);

  #forgetRemovedFrame(): void {
    if (this.removedFrame) URL.revokeObjectURL(this.removedFrame.frame.thumbBlobUrl);
    this.removedFrame = null;
  }

  restoreRemovedFrame(): void {
    const removed = this.removedFrame;
    if (!removed || this.frames.length >= MAX_FRAMES) return;
    this.removedFrame = null;
    this.frames = this.frames.toSpliced(removed.index, 0, removed.frame);
    if (removed.label) this.setFrameLabel(removed.frame.id, removed.label);
    this.setActiveFrame(removed.frame.id);
  }

  removeFrame(id: string): void {
    this.cancelSignalSampling();
    const index = this.frames.findIndex((f) => f.id === id);
    if (index < 0) return;
    this.#forgetRemovedFrame();
    this.removedFrame = {
      frame: this.frames[index],
      index,
      label: this.frameLabels[id] ?? null,
    };
    this.frames = this.frames.filter((f) => f.id !== id);
    if (id in this.frameLabels) this.setFrameLabel(id, null);
    if (this.activeFrameId === id) {
      this.activeFrameId = this.frames[0]?.id ?? null;
      this.clearPreviews();
      this.scheduleVisualPreview();
    }
  }

  setActiveFrame(id: string): void {
    if (this.activeFrameId === id) return;
    this.cancelSignalSampling();
    this.activeFrameId = id;
    this.clearPreviews();
    this.scheduleVisualPreview();
  }

  // ---- ROI management ------------------------------------------------------

  addRoi(): void {
    this.cancelSignalSampling();
    // Names must differ to be saved, also after an area in between was deleted.
    const taken = this.rois.map((roi) => roi.name.trim());
    let number = this.rois.length + 1;
    while (taken.includes(`obszar-${number}`)) number++;
    const frame = this.activeFrame;
    const geometry = frame
      ? anchoredGeometry({ width: frame.width, height: frame.height })
      : undefined;
    this.rois = [
      ...this.rois,
      blankEditorRoi(`obszar-${number}`, { x: 0.25, y: 0.25, width: 0.5, height: 0.5 }, geometry),
    ];
    this.activeRoiIdx = this.rois.length - 1;
    this.previewUpToIndex = null;
    this.scheduleVisualPreview();
  }

  deleteRoi(idx: number): void {
    this.cancelSignalSampling();
    const target = this.rois[idx];
    if (!target) return;
    this.rois = this.rois.filter((_, i) => i !== idx);
    if (this.rois.length === 0) {
      this.activeRoiIdx = -1;
    } else if (idx === this.activeRoiIdx) {
      this.activeRoiIdx = Math.min(idx, this.rois.length - 1);
    } else if (idx < this.activeRoiIdx) {
      this.activeRoiIdx = this.activeRoiIdx - 1;
    }
    this.previewUpToIndex = null;
    this.scheduleVisualPreview();
  }

  selectRoi(idx: number): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    this.activeRoiIdx = idx;
    this.previewUpToIndex = null;
    this.scheduleVisualPreview();
  }

  updateRoiRect(
    idx: number,
    rect: EditorRoi["rect"],
    coordinates: "frame" | "reference" = "frame",
  ): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const roi = this.rois[idx];
    const frame = coordinates === "frame" ? this.activeFrame : null;
    const geometry = frame
      ? anchoredGeometry(
          { width: frame.width, height: frame.height },
          isAnchored(roi.geometry) ? (roi.geometry.anchor ?? undefined) : undefined,
          storedUiScale(roi.geometry),
        )
      : roi.geometry;
    this.rois[idx] = { ...roi, rect, geometry };
    this.scheduleVisualPreview();
  }

  /** Sets how the game's interface follows resolution; anchored ROIs only. */
  setRoiUiScale(idx: number, uiScale: UiScale): void {
    if (idx < 0 || idx >= this.rois.length) return;
    const roi = this.rois[idx];
    if (!isAnchored(roi.geometry)) return;
    this.cancelSignalSampling();
    this.rois[idx] = {
      ...roi,
      // The default is written as "no field", keeping the preset byte-identical.
      geometry: anchoredGeometry(
        roi.geometry.reference,
        roi.geometry.anchor ?? undefined,
        uiScale === UI_SCALE.Fixed ? uiScale : undefined,
      ),
    };
    this.scheduleVisualPreview();
  }

  setRoiAnchor(idx: number, anchor: RoiAnchor | null): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const roi = this.rois[idx];
    const frame = this.activeFrame;
    const reference = isAnchored(roi.geometry)
      ? roi.geometry.reference
      : frame
        ? { width: frame.width, height: frame.height }
        : null;
    if (!reference) return;
    this.rois[idx] = {
      ...roi,
      geometry: anchoredGeometry(reference, anchor ?? undefined, storedUiScale(roi.geometry)),
    };
    this.scheduleVisualPreview();
  }

  updateRoiName(idx: number, name: string): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    this.rois[idx] = { ...this.rois[idx], name };
    this.scheduleVisualPreview();
  }

  /** Toggles the `Name:` rule — the legacy boolean on a preset that has no
   *  `speaker_label` yet, the colon pattern otherwise. */
  setStripSpeakerPrefix(idx: number, v: boolean): void {
    if (idx < 0 || idx >= this.rois.length) return;
    if (this.rois[idx].speaker_label) {
      this.toggleSpeakerPattern(idx, "colon_prefix", v);
      return;
    }
    this.cancelSignalSampling();
    this.rois[idx] = { ...this.rois[idx], strip_speaker_prefix: v };
    this.scheduleVisualPreview();
  }

  // ---- Speaker labels -------------------------------------------------------

  /** Applies `updater` to the ROI's speaker-label config. A legacy ROI is
   *  upgraded to the explicit equivalent of its boolean first, so the first
   *  edit never changes what the other rules did. */
  updateSpeakerLabel(idx: number, updater: (label: SpeakerLabel) => SpeakerLabel): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    const current = r.speaker_label ?? legacySpeakerLabel(r.strip_speaker_prefix);
    const next = updater(current);
    this.rois[idx] = {
      ...r,
      speaker_label: next,
      strip_speaker_prefix: (next.patterns ?? []).includes("colon_prefix"),
    };
    this.scheduleVisualPreview();
  }

  toggleSpeakerPattern(idx: number, pattern: SpeakerLabelPattern, on: boolean): void {
    this.updateSpeakerLabel(idx, (label) => {
      const rest = (label.patterns ?? []).filter((p) => p !== pattern);
      return { ...label, patterns: on ? [...rest, pattern] : rest };
    });
  }

  addSpeakerCustomPattern(idx: number): void {
    this.updateSpeakerLabel(idx, (label) => {
      const patterns = label.custom_patterns ?? [];
      if (patterns.length >= MAX_CUSTOM_PATTERNS) return label;
      return { ...label, custom_patterns: [...patterns, `[${NAME_PLACEHOLDER}]`] };
    });
  }

  updateSpeakerCustomPattern(idx: number, pIdx: number, value: string): void {
    this.updateSpeakerLabel(idx, (label) => ({
      ...label,
      custom_patterns: (label.custom_patterns ?? []).map((p, i) => (i === pIdx ? value : p)),
    }));
  }

  removeSpeakerCustomPattern(idx: number, pIdx: number): void {
    this.updateSpeakerLabel(idx, (label) => ({
      ...label,
      custom_patterns: (label.custom_patterns ?? []).filter((_, i) => i !== pIdx),
    }));
  }

  toggleSpeakerLineColor(idx: number): void {
    this.updateSpeakerLabel(idx, (label) => ({
      ...label,
      line_color: label.line_color ? null : defaultLineColor(),
    }));
  }

  updateSpeakerLineColor(
    idx: number,
    updater: (color: SpeakerLineColor) => SpeakerLineColor,
  ): void {
    const label = this.rois[idx]?.speaker_label;
    if (!label?.line_color) return;
    this.updateSpeakerLabel(idx, (l) =>
      l.line_color ? { ...l, line_color: updater(l.line_color) } : l,
    );
  }

  addSpeakerColor(idx: number, list: SpeakerColorList): void {
    this.updateSpeakerLineColor(idx, (color) => {
      const total = (color.keep ?? []).length + (color.drop ?? []).length;
      if (total >= MAX_LINE_COLORS) return color;
      return { ...color, [list]: [...(color[list] ?? []), newColor(`speaker_${list}`)] };
    });
  }

  removeSpeakerColor(idx: number, list: SpeakerColorList, cIdx: number): void {
    this.updateSpeakerLineColor(idx, (color) => ({
      ...color,
      [list]: (color[list] ?? []).filter((_, i) => i !== cIdx),
    }));
  }

  // ---- Line appearance -----------------------------------------------------

  #setLineAppearance(idx: number, next: LineAppearance | null): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    this.rois[idx] = { ...this.rois[idx], line_appearance: next };
    this.scheduleVisualPreview();
  }

  toggleLineAppearance(idx: number): void {
    const current = this.rois[idx]?.line_appearance;
    this.#setLineAppearance(idx, current ? null : defaultLineAppearance());
  }

  updateLineAppearance(idx: number, updater: (appearance: LineAppearance) => LineAppearance): void {
    const current = this.rois[idx]?.line_appearance;
    if (!current) return;
    this.#setLineAppearance(idx, updater(current));
  }

  /** Turns one condition on (with a starting value) or off. */
  toggleAppearanceCondition(idx: number, condition: keyof LineAppearance, on: boolean): void {
    this.updateLineAppearance(idx, (appearance) => {
      if (!on) return { ...appearance, [condition]: null };
      if (appearance[condition]) return appearance;
      switch (condition) {
        case "ink":
          return { ...appearance, ink: defaultLineAppearance().ink };
        case "background":
          return {
            ...appearance,
            background: { colors: [newColor("appearance_background")] },
          };
        case "height":
          return { ...appearance, height: { min_ratio: 0, max_ratio: 1 } };
      }
    });
  }

  addAppearanceColor(idx: number, list: AppearanceColorList): void {
    this.updateLineAppearance(idx, (appearance) => {
      const rule = appearance[list];
      const colors = rule?.colors ?? [];
      if (!rule || colors.length >= MAX_APPEARANCE_COLORS) return appearance;
      return {
        ...appearance,
        [list]: { ...rule, colors: [...colors, newColor(`appearance_${list}`)] },
      };
    });
  }

  removeAppearanceColor(idx: number, list: AppearanceColorList, cIdx: number): void {
    this.updateLineAppearance(idx, (appearance) => {
      const rule = appearance[list];
      if (!rule) return appearance;
      return {
        ...appearance,
        [list]: { ...rule, colors: (rule.colors ?? []).filter((_, i) => i !== cIdx) },
      };
    });
  }

  /** "To jest napis": widens the ROI's check so a correct line passes,
   *  turning the check on when it was off. */
  learnLineAppearance(idx: number, measured: LineMeasurement): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.#setLineAppearance(idx, learnFromLine(this.rois[idx].line_appearance, measured));
  }

  // ---- Pipeline (preprocessing) management ---------------------------------

  #mutatePipeline(idx: number, next: EditorRoi["pipeline"]): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    this.rois[idx] = { ...this.rois[idx], pipeline: next };
    this.scheduleVisualPreview();
  }

  addStep(idx: number, kind: StepKind): void {
    const roi = this.rois[idx];
    if (!roi) return;
    this.#mutatePipeline(idx, [...roi.pipeline, newPipelineStep(defaultStep(kind))]);
  }

  removeStep(idx: number, stepIdx: number): void {
    const roi = this.rois[idx];
    if (!roi) return;
    this.#mutatePipeline(
      idx,
      roi.pipeline.filter((_, i) => i !== stepIdx),
    );
    this.#clampPreviewIndex(idx);
  }

  duplicateStep(idx: number, stepIdx: number): void {
    const roi = this.rois[idx];
    if (!roi || !roi.pipeline[stepIdx]) return;
    const clone = newPipelineStep({ ...roi.pipeline[stepIdx].step });
    const next = [...roi.pipeline];
    next.splice(stepIdx + 1, 0, clone);
    this.#mutatePipeline(idx, next);
  }

  moveStep(idx: number, from: number, to: number): void {
    const roi = this.rois[idx];
    if (!roi) return;
    this.#mutatePipeline(idx, moveItem(roi.pipeline, from, to));
  }

  toggleStepEnabled(idx: number, stepIdx: number): void {
    const roi = this.rois[idx];
    if (!roi || !roi.pipeline[stepIdx]) return;
    const next = roi.pipeline.map((p, i) => (i === stepIdx ? { ...p, enabled: !p.enabled } : p));
    this.#mutatePipeline(idx, next);
  }

  updateStep(idx: number, stepIdx: number, step: PreprocessingStep): void {
    const roi = this.rois[idx];
    if (!roi || !roi.pipeline[stepIdx]) return;
    const next = roi.pipeline.map((p, i) => (i === stepIdx ? { ...p, step } : p));
    this.#mutatePipeline(idx, next);
  }

  applyTemplate(idx: number, steps: PreprocessingStep[]): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.previewUpToIndex = null;
    this.#mutatePipeline(idx, wrapSteps(steps));
  }

  clearPipeline(idx: number): void {
    this.previewUpToIndex = null;
    this.#mutatePipeline(idx, []);
  }

  setPreviewUpTo(index: number | null): void {
    this.cancelSignalSampling();
    this.previewUpToIndex = index;
    this.scheduleVisualPreview(0);
  }

  #clampPreviewIndex(idx: number): void {
    const roi = this.rois[idx];
    if (!roi) return;
    if (this.previewUpToIndex !== null && this.previewUpToIndex >= roi.pipeline.length) {
      this.previewUpToIndex = null;
    }
  }

  // ---- Signal detection ----------------------------------------------------

  toggleSignalDetection(idx: number): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    if (r.signal_detection) {
      this.rois[idx] = { ...r, signal_detection: null };
    } else {
      this.rois[idx] = {
        ...r,
        signal_detection: { signals: [], combinator: "any", min_signal_pixels: 32 },
      };
    }
    this.scheduleVisualPreview();
  }

  updateSignalConfig(
    idx: number,
    updater: (cfg: SubtitleDetectionConfig) => SubtitleDetectionConfig,
  ): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    if (!r.signal_detection) return;
    this.rois[idx] = { ...r, signal_detection: updater(r.signal_detection) };
    this.scheduleVisualPreview();
  }

  addSignal(idx: number): void {
    this.updateSignalConfig(idx, (cfg) => ({
      ...cfg,
      signals: [...(cfg.signals ?? []), newColor("signal")],
    }));
  }

  removeSignal(idx: number, sIdx: number): void {
    this.updateSignalConfig(idx, (cfg) => {
      const next: SubtitleDetectionConfig = {
        ...cfg,
        signals: (cfg.signals ?? []).filter((_, i) => i !== sIdx),
      };
      // Terms name signals by index: shift them, and drop what is left empty.
      if (hasVariants(cfg)) {
        next.variants = removeSignalFromVariants(cfg.variants ?? [], sIdx);
        return withVariantLegacyFloor(next);
      }
      return next;
    });
  }

  addExcludedColor(idx: number): void {
    this.updateSignalConfig(idx, (cfg) => ({
      ...cfg,
      exclude: [...(cfg.exclude ?? []), newColor("signal_exclude")],
    }));
  }

  removeExcludedColor(idx: number, eIdx: number): void {
    this.updateSignalConfig(idx, (cfg) => ({
      ...cfg,
      exclude: (cfg.exclude ?? []).filter((_, i) => i !== eIdx),
    }));
  }

  /**
   * Applies a threshold suggestion from the labelled verify run: the floor as
   * `min_ratio`, and the suggested ceilings on their signals. Other signals
   * keep their ceilings. With variants, each term takes its suggested floor.
   */
  applyMaskTuning(idx: number, suggestion: TuningSuggestion): void {
    const round = (ratio: number) => Number(ratio.toFixed(5));
    const termFloors = suggestion.variants?.termFloors;
    if (termFloors) {
      this.updateSignalConfig(idx, (cfg) =>
        withVariantLegacyFloor({
          ...cfg,
          variants: (cfg.variants ?? []).map((v, vi) => ({
            terms: v.terms.map((t, ti) => {
              const floor = termFloors[vi]?.[ti];
              return floor == null ? t : { ...t, min_ratio: round(floor) };
            }),
          })),
        }),
      );
      return;
    }
    const floor = suggestion.floorRatio;
    if (floor === null) return;
    this.updateSignalConfig(idx, (cfg) => ({
      ...cfg,
      min_ratio: round(floor),
      signals: (cfg.signals ?? []).map((signal, i) => {
        const ceiling = suggestion.ceilings.find((c) => c.signal === i);
        return ceiling ? { ...signal, max_ratio: round(ceiling.ratio) } : signal;
      }),
    }));
  }

  /**
   * "This screenshot shows a subtitle": sets the mask's minimum to half of
   * what the active frame measures. The preview runs first, because the one on
   * screen may predate the last edit; an edit made meanwhile wins. With
   * variants the author names the `variant` this screenshot shows.
   */
  async setMaskFloorFromFrame(variant?: number): Promise<boolean> {
    const key = this.#currentVisualKey;
    if (key === null) return false;
    if (this.#visualDebounce) clearTimeout(this.#visualDebounce);
    await this.runVisualPreview();
    const preview = this.visualPreview;
    const cfg = this.activeRoi?.signal_detection;
    if (!preview || !cfg || this.#visualKey !== key || this.#currentVisualKey !== key) return false;
    if (variant !== undefined) {
      const floors = variantFloorsFromFrame(preview.signal_diagnostics, variant);
      if (floors === null) return false;
      this.updateSignalConfig(this.activeRoiIdx, (c) => {
        const variants = copyVariants(c.variants ?? []);
        variants[variant].terms.forEach((term, t) => {
          term.min_ratio = Math.min(floors[t], term.max_ratio ?? 1);
        });
        return withVariantLegacyFloor({ ...c, variants });
      });
      return true;
    }
    const floor = floorFromFrame(cfg, preview.signal_diagnostics, preview.signal_pixel_counts);
    if (floor === null) return false;
    this.updateSignalConfig(this.activeRoiIdx, (c) => ({ ...c, min_ratio: floor }));
    return true;
  }

  setShowSignalMask(show: boolean): void {
    this.showSignalMask = show;
  }

  /** Marks a frame as showing a subtitle or not; `null` clears the mark. */
  setFrameLabel(frameId: string, label: FrameLabel | null): void {
    const next = { ...this.frameLabels };
    if (label === null) delete next[frameId];
    else next[frameId] = label;
    this.frameLabels = next;
  }

  // ---- Signal screenshot sampling -----------------------------------------

  /**
   * Starts sampling for one signal in the active frame. Returns `false` when
   * the editor has no frame or the target no longer exists — the controls
   * render that as a disabled action instead of an error.
   */
  beginSignalSampling(roiIdx: number, signalIdx: number, list: SamplingList = "signal"): boolean {
    this.cancelSignalSampling();
    const frame = this.activeFrame;
    const roi = this.rois[roiIdx];
    const signal = samplingSignals(roi, list)?.[signalIdx];
    if (!frame || !roi || !signal || this.activeRoiIdx !== roiIdx) return false;
    this.#openSampling(frame.id, roiIdx, signalIdx, list, signal, false);
    return true;
  }

  /**
   * Starts sampling a colour that does not exist yet. The list only grows when
   * a pixel is picked, so cancelling leaves nothing to clean up.
   */
  beginColorAppend(roiIdx: number, list: SamplingList): boolean {
    this.cancelSignalSampling();
    const frame = this.activeFrame;
    const roi = this.rois[roiIdx];
    const signals = samplingSignals(roi, list);
    if (!frame || !signals || this.activeRoiIdx !== roiIdx || listIsFull(roi, list)) return false;
    this.#openSampling(frame.id, roiIdx, signals.length, list, newColor(list), true);
    return true;
  }

  #openSampling(
    frameId: string,
    roiIdx: number,
    signalIdx: number,
    list: SamplingList,
    signal: SubtitleSignal,
    append: boolean,
  ): void {
    this.signalSampling = {
      token: ++this.#samplingToken,
      frameId,
      roiIdx,
      list,
      append,
      signalIdx,
      signalNumber: signalIdx + 1,
      label: `${SAMPLING_LABEL[list]} ${signalIdx + 1}`,
      expectedColor: [...signal.color] as [number, number, number],
      expectedTolerance: signal.tolerance,
      expectedSignal: copySignal(signal),
    };
  }

  /**
   * Writes a sampled RGB triplet to the sampling target. The token, frame,
   * active ROI and the target signal's activation-time colour/tolerance are
   * all re-checked here; any mismatch cancels instead of painting another
   * signal. A multi-point sample also passes the `fit` (the tolerance fields
   * of the signal's colour model) that covers its points; a single-pixel
   * sample omits it and keeps the signal's own model. On
   * success the sampling session ends and the normal preview debounce runs.
   */
  applySignalSample(
    token: number,
    color: [number, number, number],
    fit: SignalFit | null = null,
  ): boolean {
    const target = this.signalSampling;
    if (!target || target.token !== token) return false;
    const roi = this.rois[target.roiIdx];
    const signals = samplingSignals(roi, target.list);
    const signal = signals?.[target.signalIdx];
    const slotStillValid = target.append
      ? signals?.length === target.signalIdx && !listIsFull(roi, target.list)
      : signal !== undefined && sameSignal(signal, target.expectedSignal);
    const targetStillValid =
      this.activeFrame?.id === target.frameId &&
      this.activeRoiIdx === target.roiIdx &&
      slotStillValid;
    if (!targetStillValid || !roi || !signals) {
      this.cancelSignalSampling();
      return false;
    }

    const nextColor = color.map((channel) => Math.max(0, Math.min(255, Math.round(channel)))) as [
      number,
      number,
      number,
    ];
    const next = withSample(signal ?? target.expectedSignal, nextColor, fit);
    this.rois[target.roiIdx] = withSamplingSignals(
      roi,
      target.list,
      target.append
        ? [...signals, next]
        : signals.map((s, i) => (i === target.signalIdx ? next : s)),
    );
    this.signalSampling = null;
    this.#samplingToken++;
    this.#showRecentSample({
      roiIdx: target.roiIdx,
      list: target.list,
      signalIdx: target.signalIdx,
      color: nextColor,
      tolerance: next.tolerance,
    });
    this.scheduleVisualPreview();
    return true;
  }

  setMatchPreview(preview: MatchPreview | null): void {
    this.matchPreview = preview;
  }

  #showRecentSample(sample: RecentSample | null): void {
    if (this.#recentSampleTimer !== null) clearTimeout(this.#recentSampleTimer);
    this.#recentSampleTimer = null;
    this.recentSample = sample;
    if (sample === null) return;
    this.#recentSampleTimer = setTimeout(() => {
      this.#recentSampleTimer = null;
      this.recentSample = null;
    }, RECENT_SAMPLE_MS);
  }

  cancelSignalSampling(): void {
    if (!this.signalSampling) return;
    this.signalSampling = null;
    this.#samplingToken++;
  }

  // ---- Center line ---------------------------------------------------------

  toggleCenterLineFilter(idx: number): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    this.rois[idx] = {
      ...r,
      // Turning it on starts with one centred band — an empty band list is a
      // filter that does nothing, which reads as a bug to the author.
      center_line_filter: r.center_line_filter ? null : { bands: [centeredBand(NEW_BAND_WIDTH)] },
    };
    this.scheduleVisualPreview();
  }

  #updateBands(idx: number, updater: (bands: CenterLineBand[]) => CenterLineBand[]): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    if (!r.center_line_filter) return;
    this.rois[idx] = {
      ...r,
      center_line_filter: { bands: updater(r.center_line_filter.bands ?? []) },
    };
    this.scheduleVisualPreview();
  }

  addCenterLineBand(idx: number): void {
    this.#updateBands(idx, (bands) => [...bands, centeredBand(NEW_BAND_WIDTH)]);
  }

  removeCenterLineBand(idx: number, bandIdx: number): void {
    this.#updateBands(idx, (bands) => bands.filter((_, i) => i !== bandIdx));
  }

  updateCenterLineBand(idx: number, bandIdx: number, patch: Partial<CenterLineBand>): void {
    this.#updateBands(idx, (bands) =>
      bands.map((b, i) => (i === bandIdx ? { ...b, ...patch } : b)),
    );
  }

  // ---- Multi-line tracking -------------------------------------------------

  toggleMultiLine(idx: number): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    this.rois[idx] = {
      ...r,
      multi_line: r.multi_line ? null : { ...MULTI_LINE_DEFAULTS },
    };
    this.scheduleVisualPreview();
  }

  updateMultiLine(idx: number, patch: Partial<MultiLineTracking>): void {
    if (idx < 0 || idx >= this.rois.length) return;
    this.cancelSignalSampling();
    const r = this.rois[idx];
    if (!r.multi_line) return;
    this.rois[idx] = { ...r, multi_line: { ...r.multi_line, ...patch } };
    this.scheduleVisualPreview();
  }

  // ---- Undo ----------------------------------------------------------------

  history = new RoiHistory();

  #snapshot(): RoiSnapshot {
    return { rois: $state.snapshot(this.rois) as EditorRoi[], activeRoiIdx: this.activeRoiIdx };
  }

  /** Call from an effect: reads every area, so any edit runs it again. */
  recordHistory(): void {
    const snapshot = this.#snapshot();
    untrack(() => this.history.record(snapshot));
  }

  /** Makes the current areas the state undo cannot go past. */
  resetHistory(): void {
    this.history.reset(this.#snapshot());
  }

  #apply(snapshot: RoiSnapshot | null): void {
    if (!snapshot) return;
    this.cancelSignalSampling();
    this.matchPreview = null;
    this.#showRecentSample(null);
    // A fresh copy so later edits never reach the history entry. Not
    // `structuredClone`: from another realm (a test's VM context) it returns
    // arrays Svelte will not proxy, and every later edit would be lost.
    this.rois = unwrap(snapshot.rois);
    this.activeRoiIdx = Math.min(snapshot.activeRoiIdx, this.rois.length - 1);
    this.previewUpToIndex = null;
    this.scheduleVisualPreview();
  }

  undo(): void {
    this.#apply(this.history.undo());
  }

  redo(): void {
    this.#apply(this.history.redo());
  }

  // ---- Loading an existing preset -----------------------------------------

  async loadPreset(preset: Preset, idLabel: string): Promise<void> {
    this.cancelSignalSampling();
    this.rois = preset.rois.map(fromPreset);
    this.activeRoiIdx = this.rois.length > 0 ? 0 : -1;
    this.previewUpToIndex = null;
    // Reference screenshots belong to the game, not the preset: an author
    // loading another preset for the same game keeps comparing it against
    // the frames already imported. Results computed with the old ROIs go.
    this.clearPreviews();
    this.verifyResults = null;
    this.matchPreview = null;
    this.#loadedPresetMeta = { label: idLabel };
    this.scheduleVisualPreview();
  }

  #loadedPresetMeta = $state<{
    label: string;
  } | null>(null);

  get loadedPresetMeta() {
    return this.#loadedPresetMeta;
  }

  /**
   * RoiPreset views of all ROIs — used by the page to build/save the preset.
   * A `% ROI` mask floor also refreshes `min_signal_pixels` for older apps.
   */
  get roiPresets(): RoiPreset[] {
    const frame = this.activeFrame;
    return this.rois.map((roi) => withLegacyFloor(toPreset(roi), frame));
  }

  // ---- View state ---------------------------------------------------------

  /** Before/after images for the preprocessing slider, or `null` without a preview. */
  get visualBeforeAfter(): { before: string; after: string } | null {
    const frame = this.visualPreviewFrame;
    if (!this.visualPreview || frame === null) return null;
    // A signal-blocked frame never reached preprocessing: both sides are the frame.
    return { before: frame, after: this.visualPreview.after_png ?? frame };
  }

  #setVisualPreview(result: RoiPreviewResult | null, frame: string | null): void {
    this.visualPreview = result;
    this.visualPreviewFrame = result ? frame : null;
    this.#visualKey = null;
  }

  clearPreviews(): void {
    this.cancelSignalSampling();
    this.#setVisualPreview(null, null);
    this.visualError = null;
    this.#ocrSeq++;
    this.#ocrResponse = null;
    this.#ocrPendingKey = null;
    this.#visualCache.clear();
    this.#ocrCache.clear();
    if (this.#visualAbort) {
      this.#visualAbort.abort();
      this.#visualAbort = null;
    }
    if (this.#visualDebounce) {
      clearTimeout(this.#visualDebounce);
      this.#visualDebounce = null;
    }
  }

  // ---- Visual preview (auto, no OCR) --------------------------------------

  scheduleVisualPreview(delayMs = DEFAULT_PREVIEW_DEBOUNCE_MS): void {
    if (this.#visualDebounce) clearTimeout(this.#visualDebounce);
    this.#visualDebounce = setTimeout(() => {
      void this.runVisualPreview();
    }, delayMs);
  }

  get #currentVisualKey(): string | null {
    const preset = this.activeRoiPreset;
    const frame = this.activeFrame;
    return preset && frame ? this.#cacheKey(frame.id, preset, this.#previewStepCount) : null;
  }

  #cacheKey(frameId: string, preset: RoiPreset, previewUpTo: number | null): string {
    return `${frameId}:${JSON.stringify(preset)}:${previewUpTo ?? "full"}`;
  }

  async runVisualPreview(): Promise<void> {
    const preset = this.activeRoiPreset;
    const frame = this.activeFrame;
    if (!preset || !frame) return;
    if (this.#visualAbort) this.#visualAbort.abort();
    const controller = new AbortController();
    this.#visualAbort = controller;
    const seq = ++this.#visualSeq;

    const previewUpTo = this.#previewStepCount;
    const cacheKey = this.#cacheKey(frame.id, preset, previewUpTo);
    const cached = this.#visualCache.get(cacheKey);
    if (cached) {
      this.#setVisualPreview(cached, frame.base64);
      this.#visualKey = cacheKey;
      this.visualError = null;
      this.visualLoading = false;
      return;
    }

    this.visualLoading = true;
    this.visualError = null;
    try {
      const result = await commands.devRoiPreviewFromImage(
        frame.base64,
        unwrap(preset),
        unwrap(this.ocrSettings),
        false,
        previewUpTo,
      );
      if (controller.signal.aborted || seq !== this.#visualSeq) return;
      this.#visualCache.set(cacheKey, result);
      this.#setVisualPreview(result, frame.base64);
      this.#visualKey = cacheKey;
    } catch (e) {
      if (controller.signal.aborted || seq !== this.#visualSeq) return;
      this.visualError = String(e);
      this.#setVisualPreview(null, null);
    } finally {
      if (seq === this.#visualSeq) {
        this.visualLoading = false;
      }
    }
  }

  // ---- OCR (on demand) -----------------------------------------------------

  #ocrKey(frameId: string, preset: RoiPreset): string {
    return this.#cacheKey(frameId, preset, null) + ":" + JSON.stringify(this.ocrSettings);
  }

  async runOcr(): Promise<void> {
    const preset = this.activeRoiPreset;
    const frame = this.activeFrame;
    if (!preset || !frame) return;
    const cacheKey = this.#ocrKey(frame.id, preset);
    if (this.#ocrPendingKey === cacheKey) return;

    const seq = ++this.#ocrSeq;
    this.#ocrPendingKey = null;
    const cached = this.#ocrCache.get(cacheKey);
    if (cached) {
      this.#ocrResponse = { key: cacheKey, result: cached, error: null };
      return;
    }

    this.#ocrPendingKey = cacheKey;
    this.#ocrResponse = null;
    try {
      const result = await commands.devRoiPreviewFromImage(
        frame.base64,
        unwrap(preset),
        unwrap(this.ocrSettings),
        true,
        null,
      );
      if (seq !== this.#ocrSeq) return;
      this.#ocrCache.set(cacheKey, result);
      this.#ocrResponse = { key: cacheKey, result, error: null };
    } catch (e) {
      if (seq === this.#ocrSeq) {
        this.#ocrResponse = { key: cacheKey, result: null, error: String(e) };
      }
    } finally {
      if (seq === this.#ocrSeq) this.#ocrPendingKey = null;
    }
  }

  // ---- Verify on all -------------------------------------------------------

  async verifyAll(): Promise<void> {
    const preset = this.activeRoiPreset;
    if (!preset || this.frames.length === 0) return;
    if (this.verifyingAll) return;
    this.verifyingAll = true;
    this.verifyResults = null;
    this.verifyProgress = { done: 0, total: this.frames.length };
    const results: VerifyResult[] = [];
    const key = this.#currentVerifyKey;
    try {
      const presetClone = unwrap(preset);
      for (let i = 0; i < this.frames.length; i++) {
        const f = this.frames[i];
        const start = performance.now();
        try {
          const res = await commands.devRoiPreviewFromImage(
            f.base64,
            unwrap(presetClone),
            unwrap(this.ocrSettings),
            true,
            null,
          );
          results.push({
            frameId: f.id,
            originLabel: f.originLabel,
            thumbBlobUrl: f.thumbBlobUrl,
            signalBlocked: res.signal_blocked,
            signalPixelCount: res.signal_pixel_count,
            signalDiagnostics: res.signal_diagnostics,
            signalPixelCounts: res.signal_pixel_counts,
            recognizedCount: res.recognized.length,
            recognizedText: res.recognized.map((line) => line.text),
            rejectedReason: res.rejected_reason,
            appearanceRejected: (res.appearance_rejected ?? []).length > 0,
            totalMs: performance.now() - start,
            ocrError: res.ocr_error,
            frameWidth: f.width,
            frameHeight: f.height,
            lineHeightRatios: [
              ...res.recognized.map((line) => line.appearance?.height_ratio),
              ...(res.appearance_rejected ?? []).map((r) => r.line.appearance?.height_ratio),
            ].filter((r): r is number => r != null && Number.isFinite(r) && r > 0),
          });
        } catch (e) {
          results.push({
            frameId: f.id,
            originLabel: f.originLabel,
            thumbBlobUrl: f.thumbBlobUrl,
            signalBlocked: false,
            signalPixelCount: 0,
            signalDiagnostics: null,
            signalPixelCounts: [],
            recognizedCount: 0,
            recognizedText: [],
            rejectedReason: null,
            appearanceRejected: false,
            totalMs: performance.now() - start,
            ocrError: String(e),
            frameWidth: f.width,
            frameHeight: f.height,
            lineHeightRatios: [],
          });
        }
        this.verifyProgress = { done: i + 1, total: this.frames.length };
      }
      this.verifyResults = results;
      this.#verifiedKey = key;
    } finally {
      this.verifyingAll = false;
    }
  }

  destroy(): void {
    this.#forgetRemovedFrame();
    for (const f of this.frames) {
      URL.revokeObjectURL(f.thumbBlobUrl);
    }
    this.frames = [];
    this.clearPreviews();
    this.#showRecentSample(null);
    this.matchPreview = null;
    this.frameLabels = {};
    clearFrameBufferCache();
    // Free the MNN engines when leaving the page — their session arenas
    // otherwise stay resident until a session stop. Fire-and-forget; the
    // backend no-ops if a session is running.
    void commands.devReleaseOcrResources().catch(() => {});
  }

  async #decodeImage(src: string): Promise<HTMLImageElement> {
    return await new Promise<HTMLImageElement>((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => reject(new Error("decode failed"));
      img.src = src;
    });
  }
}
