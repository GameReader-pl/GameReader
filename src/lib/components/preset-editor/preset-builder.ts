import type { Preset, RoiPreset } from "#lib/bindings.ts";
import { copySignalDetection, signalDetectionError } from "./signal-detection-model";
import {
  copyCenterLineFilter,
  copyMultiLine,
  COALESCE_FRAMES_MAX,
  FORGET_FRAMES_MAX,
  FORGET_FRAMES_MIN,
} from "./editor-roi";
import { copySpeakerLabel, legacyStripFlag, speakerLabelError } from "./speaker-label";
import { copyLineAppearance, lineAppearanceError } from "./line-appearance";
import { anchoredGeometry, isAnchored, stretchGeometry } from "./roi-geometry";

const MAX_ROI_NAME_LEN = 128;

export function validateRois(rois: RoiPreset[]): string | null {
  if (rois.length === 0) return "Dodaj obszar napisów";
  const seen = new Set<string>();
  for (const roi of rois) {
    const trimmed = roi.name.trim();
    if (!trimmed) return "Wpisz nazwę obszaru w sekcji „Ramka”";
    if (trimmed.length > MAX_ROI_NAME_LEN) {
      return `Nazwa obszaru „${trimmed}” jest za długa (najwyżej ${MAX_ROI_NAME_LEN} znaków)`;
    }
    if (seen.has(trimmed))
      return `Dwa obszary mają nazwę „${trimmed}”. Zmień jedną z nich w sekcji „Ramka”`;
    seen.add(trimmed);

    const error =
      validateGeometry(roi, trimmed) ??
      validateCenterLineBands(roi, trimmed) ??
      validateMultiLine(roi, trimmed) ??
      validateSignalDetection(roi, trimmed) ??
      validateSpeakerLabel(roi, trimmed) ??
      validateLineAppearance(roi, trimmed);
    if (error) return error;
  }
  return null;
}

/** Mirrors the rect + anchored-reference checks in `RoiPreset::validate`. */
function validateGeometry(roi: RoiPreset, roiName: string): string | null {
  const r = roi.rect;
  const x = r.x ?? 0;
  const y = r.y ?? 0;
  const w = r.width ?? 0;
  const h = r.height ?? 0;
  if (x < 0 || y < 0 || x + w > 1 || y + h > 1 || w <= 0 || h <= 0) {
    return `Obszar „${roiName}”: ramka musi mieścić się na ekranie i mieć niezerowy rozmiar`;
  }
  const geometry = roi.geometry ?? stretchGeometry();
  if (isAnchored(geometry) && (geometry.reference.width < 1 || geometry.reference.height < 1)) {
    return `Obszar „${roiName}”: brak rozmiaru ekranu, dla którego ustawiono ramkę`;
  }
  return null;
}

/** Mirrors `SubtitleDetectionConfig::validate`. */
function validateSignalDetection(roi: RoiPreset, roiName: string): string | null {
  const error = signalDetectionError(roi.signal_detection ?? null);
  return error ? `Obszar „${roiName}”: ${error}` : null;
}

function validateSpeakerLabel(roi: RoiPreset, roiName: string): string | null {
  const rotates = (roi.preprocessing ?? []).some((step) => step.kind === "rotate");
  const error = speakerLabelError(roi.speaker_label, rotates);
  return error ? `Obszar „${roiName}”: ${error}` : null;
}

function validateLineAppearance(roi: RoiPreset, roiName: string): string | null {
  const rotates = (roi.preprocessing ?? []).some((step) => step.kind === "rotate");
  const error = lineAppearanceError(roi.line_appearance, rotates);
  return error ? `Obszar „${roiName}”: ${error}` : null;
}

/** Mirrors `MultiLineTracking::validate` bounds. */
function validateMultiLine(roi: RoiPreset, roiName: string): string | null {
  const multiLine = roi.multi_line;
  if (!multiLine) return null;
  const coalesce = multiLine.coalesce_frames ?? 0;
  const forget = multiLine.forget_frames ?? 0;
  if (!Number.isInteger(coalesce) || coalesce < 0 || coalesce > COALESCE_FRAMES_MAX) {
    return `Obszar „${roiName}”: czekanie na resztę kwestii musi być liczbą od 0 do ${COALESCE_FRAMES_MAX}`;
  }
  if (!Number.isInteger(forget) || forget < FORGET_FRAMES_MIN || forget > FORGET_FRAMES_MAX) {
    return `Obszar „${roiName}”: przerwa przed powtórką musi być liczbą od ${FORGET_FRAMES_MIN} do ${FORGET_FRAMES_MAX}`;
  }
  return null;
}

/**
 * Mirrors `CenterLineFilter::validate` — disabled bands are checked too, so a
 * band cannot hold values that would misbehave once re-enabled.
 */
function validateCenterLineBands(roi: RoiPreset, roiName: string): string | null {
  const bands = roi.center_line_filter?.bands ?? [];
  for (const [i, band] of bands.entries()) {
    const start = band.start_ratio ?? 0;
    const width = band.width_ratio ?? 0;
    if (!Number.isFinite(start) || !Number.isFinite(width)) {
      return `Obszar „${roiName}”, pas ${i + 1}: przesuń krawędzie pasa`;
    }
    if (start < 0 || start > 1 || width <= 0 || width > 1 || start + width > 1) {
      return `Obszar „${roiName}”, pas ${i + 1}: pas musi mieścić się w ramce`;
    }
  }
  return null;
}

export type BuildPresetInput = {
  rois: RoiPreset[];
};

export function buildPreset(input: BuildPresetInput): Preset {
  const cleanedRois: RoiPreset[] = input.rois.map((r) => {
    const geometry = r.geometry ?? stretchGeometry();
    return {
      name: r.name,
      rect: { ...r.rect },
      geometry: isAnchored(geometry)
        ? anchoredGeometry(geometry.reference, geometry.anchor ?? undefined, geometry.ui_scale)
        : stretchGeometry(),
      preprocessing: (r.preprocessing ?? []).map((p) => ({ ...p })),
      signal_detection: copySignalDetection(r.signal_detection),
      center_line_filter: copyCenterLineFilter(r.center_line_filter),
      line_appearance: copyLineAppearance(r.line_appearance),
      strip_speaker_prefix: legacyStripFlag(
        r.speaker_label ?? null,
        r.strip_speaker_prefix ?? false,
      ),
      speaker_label: copySpeakerLabel(r.speaker_label),
      multi_line: copyMultiLine(r.multi_line),
    };
  });
  return { rois: cleanedRois };
}
