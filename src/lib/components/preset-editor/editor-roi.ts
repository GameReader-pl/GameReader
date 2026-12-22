// The editor's in-memory ROI model. Identical to `RoiPreset` except the
// preprocessing pipeline is stored as `PipelineStep[]` (stable ids + per-step
// enable). Converted to/from the wire `RoiPreset` at the edges (load, preview,
// save).

import type {
  CenterLineFilter,
  LineAppearance,
  MultiLineTracking,
  RoiGeometry,
  RoiPreset,
  RoiRect,
} from "#lib/bindings.ts";
import { anchoredGeometry, isAnchored, stretchGeometry } from "./roi-geometry";
import { toSteps, wrapSteps, type PipelineStep } from "./pipeline-model";
import { copyLineAppearance } from "./line-appearance";
import { copySignalDetection } from "./signal-detection-model";
import { copySpeakerLabel, defaultSpeakerLabel, legacyStripFlag } from "./speaker-label";

export type EditorRoi = {
  name: string;
  rect: RoiRect;
  geometry: RoiGeometry;
  pipeline: PipelineStep[];
  signal_detection: RoiPreset["signal_detection"];
  center_line_filter: RoiPreset["center_line_filter"];
  /** Per-line appearance check; null when off. */
  line_appearance: LineAppearance | null;
  /** Legacy switch; only read while `speaker_label` is null. */
  strip_speaker_prefix: boolean;
  /** Null for a preset written before the field existed — it keeps its
   *  legacy meaning until the author edits the speaker-label section. */
  speaker_label: RoiPreset["speaker_label"];
  multi_line: RoiPreset["multi_line"];
};

/** Deep-copy the band list so editor state never aliases a wire object. */
export function copyCenterLineFilter(
  filter: CenterLineFilter | null | undefined,
): CenterLineFilter | null {
  if (!filter) return null;
  return {
    bands: (filter.bands ?? []).map((b) => ({ ...b })),
  };
}

/** Defaults mirroring `gr_core::MultiLineTracking::default` — no coalescing,
 *  so enabling tracking never costs a capture interval of playback latency. */
export const MULTI_LINE_DEFAULTS: MultiLineTracking = {
  coalesce_frames: 0,
  forget_frames: 5,
};

/** Bounds mirroring the consts in `gr_core::multi_line_tracking`. */
export const COALESCE_FRAMES_MAX = 10;
export const FORGET_FRAMES_MIN = 1;
export const FORGET_FRAMES_MAX = 60;

/** Copy so editor state never aliases a wire object, healing missing fields
 *  to the Rust defaults (they are `#[serde(default)]` on that side). */
export function copyMultiLine(
  multiLine: MultiLineTracking | null | undefined,
): MultiLineTracking | null {
  if (!multiLine) return null;
  return {
    coalesce_frames: multiLine.coalesce_frames ?? MULTI_LINE_DEFAULTS.coalesce_frames,
    forget_frames: multiLine.forget_frames ?? MULTI_LINE_DEFAULTS.forget_frames,
  };
}

export function blankEditorRoi(
  name: string,
  rect: RoiRect,
  geometry: RoiGeometry = stretchGeometry(),
): EditorRoi {
  return {
    name,
    rect,
    geometry,
    pipeline: [],
    signal_detection: null,
    center_line_filter: null,
    line_appearance: null,
    // Kept equal to "colon pattern on" for older apps; off by default.
    strip_speaker_prefix: false,
    speaker_label: defaultSpeakerLabel(),
    multi_line: null,
  };
}

function copyGeometry(geometry: RoiGeometry): RoiGeometry {
  return isAnchored(geometry)
    ? anchoredGeometry(geometry.reference, geometry.anchor ?? undefined, geometry.ui_scale)
    : stretchGeometry();
}

export function fromPreset(roi: RoiPreset): EditorRoi {
  return {
    name: roi.name,
    rect: { ...roi.rect },
    geometry: copyGeometry(roi.geometry ?? stretchGeometry()),
    pipeline: wrapSteps((roi.preprocessing ?? []).map((s) => ({ ...s }))),
    signal_detection: copySignalDetection(roi.signal_detection),
    center_line_filter: copyCenterLineFilter(roi.center_line_filter),
    line_appearance: copyLineAppearance(roi.line_appearance),
    strip_speaker_prefix: roi.strip_speaker_prefix ?? false,
    speaker_label: copySpeakerLabel(roi.speaker_label),
    multi_line: copyMultiLine(roi.multi_line),
  };
}

export function toPreset(roi: EditorRoi): RoiPreset {
  return {
    name: roi.name,
    rect: { ...roi.rect },
    geometry: copyGeometry(roi.geometry),
    preprocessing: toSteps(roi.pipeline),
    signal_detection: copySignalDetection(roi.signal_detection),
    center_line_filter: copyCenterLineFilter(roi.center_line_filter),
    line_appearance: copyLineAppearance(roi.line_appearance),
    strip_speaker_prefix: legacyStripFlag(roi.speaker_label ?? null, roi.strip_speaker_prefix),
    speaker_label: copySpeakerLabel(roi.speaker_label),
    multi_line: copyMultiLine(roi.multi_line),
  };
}
