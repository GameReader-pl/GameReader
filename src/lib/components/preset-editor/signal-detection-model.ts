// Editor-side model of `SubtitleDetectionConfig`: copying, validation that
// mirrors `SubtitleDetectionConfig::validate`, and the legacy pixel floor an
// app that predates `min_ratio` falls back to.
import type { RoiPreset, SubtitleDetectionConfig, SubtitleSignal } from "#lib/bindings.ts";
import { floorPixels } from "./signal-mask";
import { copyVariants, variantsError } from "./mask-variants";
import { MAX_HUE_TOLERANCE, MAX_OUTLINE_RADIUS } from "./color-model";
import { isAnchored, mapSpecToFramePx, stretchGeometry } from "./roi-geometry";

type FrameSize = { width: number; height: number };

/** Default floor when switching to `% ROI` with no frame to convert from. */
export const DEFAULT_MIN_RATIO = 0.005;

export function copySignal(signal: SubtitleSignal): SubtitleSignal {
  const copy: SubtitleSignal = {
    color: [...signal.color] as [number, number, number],
    tolerance: signal.tolerance,
  };
  if (signal.max_ratio != null) copy.max_ratio = signal.max_ratio;
  if (signal.tolerance_rgb) copy.tolerance_rgb = [...signal.tolerance_rgb];
  if (signal.hsv) copy.hsv = { ...signal.hsv };
  if (signal.outline) {
    copy.outline = {
      ...signal.outline,
      color: signal.outline.color ? [...signal.outline.color] : null,
    };
  }
  return copy;
}

/**
 * Deep copy that keeps every field. Optional fields are written only when
 * used, so a preset that uses none of them keeps its original JSON shape.
 */
export function copySignalDetection(
  cfg: SubtitleDetectionConfig | null | undefined,
): SubtitleDetectionConfig | null {
  if (!cfg) return null;
  const copy: SubtitleDetectionConfig = {
    signals: (cfg.signals ?? []).map(copySignal),
    combinator: cfg.combinator,
    min_signal_pixels: cfg.min_signal_pixels,
  };
  if (cfg.min_ratio != null) copy.min_ratio = cfg.min_ratio;
  if (cfg.exclude && cfg.exclude.length > 0) copy.exclude = cfg.exclude.map(copySignal);
  if (cfg.variants && cfg.variants.length > 0) copy.variants = copyVariants(cfg.variants);
  return copy;
}

function isShare(value: number, allowZero: boolean): boolean {
  return Number.isFinite(value) && value <= 1 && (allowZero ? value >= 0 : value > 0);
}

/** Polish message for the first rule `validate()` would reject, else `null`. */
export function signalDetectionError(cfg: SubtitleDetectionConfig | null): string | null {
  if (!cfg) return null;
  if (cfg.min_ratio != null && !isShare(cfg.min_ratio, true)) {
    return "minimalny udział maski musi mieścić się w 0–100% obszaru";
  }
  const signals = cfg.signals ?? [];
  const capped = [...signals, ...(cfg.exclude ?? [])];
  if (capped.some((s) => s.max_ratio != null && !isShare(s.max_ratio, false))) {
    return "maksymalny udział koloru musi być większy od 0% i najwyżej 100% obszaru";
  }
  const modelError = capped.map(signalModelError).find((e) => e !== null);
  if (modelError) return modelError;
  const variants = variantsError(cfg);
  if (variants) return variants;
  const floor = cfg.min_ratio;
  if (cfg.combinator === "all" && floor != null) {
    const below = signals.findIndex((s) => s.max_ratio != null && s.max_ratio < floor);
    if (below >= 0) {
      return `kolor ${below + 1} ma maksimum poniżej minimum — przy „Wszystkie kolory” żaden zrzut by nie przeszedł`;
    }
  }
  return null;
}

/** Mirrors the colour-model half of `SubtitleSignal::validate`. */
export function signalModelError(signal: SubtitleSignal): string | null {
  if (signal.hsv && signal.tolerance_rgb) {
    return "kolor może mieć tolerancję R/G/B albo HSV, nie obie";
  }
  if (signal.hsv && !(signal.hsv.hue >= 0 && signal.hsv.hue <= MAX_HUE_TOLERANCE)) {
    return `tolerancja odcienia musi mieścić się w 0–${MAX_HUE_TOLERANCE}°`;
  }
  const radius = signal.outline?.radius;
  if (radius != null && !(radius >= 1 && radius <= MAX_OUTLINE_RADIUS)) {
    return `promień obrysu musi mieścić się w 1–${MAX_OUTLINE_RADIUS} px`;
  }
  return null;
}

/**
 * The ROI's area in pixels on the author's reference frame: the anchored
 * reference when the ROI has one, else `frame`. `null` without either.
 */
export function roiReferenceArea(roi: RoiPreset, frame: FrameSize | null): number | null {
  const geometry = roi.geometry ?? stretchGeometry();
  const size = isAnchored(geometry) ? geometry.reference : frame;
  if (!size || size.width < 1 || size.height < 1) return null;
  const px = mapSpecToFramePx(roi.rect, geometry, size.width, size.height);
  const area = Math.round(px.width) * Math.round(px.height);
  return area > 0 ? area : null;
}

/**
 * Keeps `min_signal_pixels` equal to the `min_ratio` floor on the reference
 * frame, so an older app applies the same threshold. Unchanged without a
 * ratio or a known area.
 */
export function withLegacyFloor(roi: RoiPreset, frame: FrameSize | null): RoiPreset {
  const cfg = roi.signal_detection;
  if (!cfg || cfg.min_ratio == null) return roi;
  const area = roiReferenceArea(roi, frame);
  if (area === null) return roi;
  const floor = floorPixels(cfg, area);
  if (floor === cfg.min_signal_pixels) return roi;
  return { ...roi, signal_detection: { ...cfg, min_signal_pixels: floor } };
}

/** `0.0125` → `"1,25%"`; Polish decimal comma, up to `digits` decimals. */
export function formatShare(ratio: number, digits = 2): string {
  return `${(ratio * 100).toLocaleString("pl-PL", { maximumFractionDigits: digits })}%`;
}

/**
 * `"1 563 px (0,3%)"`: what a colour covers, in the pixels its thresholds are
 * typed in, with the share beside it.
 */
export function formatPixelCoverage(count: number, total: number): string {
  const ratio = total > 0 ? count / total : 0;
  const share = ratio > 0 && ratio < 0.001 ? "<0,1%" : formatShare(ratio, 1);
  return `${count.toLocaleString("pl-PL")} px (${share})`;
}

/** A share as the value of a percent field; empty when there is none. */
export function percentValue(ratio: number | null | undefined): string {
  return ratio == null ? "" : String(Number((ratio * 100).toFixed(4)));
}

/** Parses a percent typed by the author (`"1,5"` or `"1.5"`) into a share. */
export function parsePercent(text: string): number | null {
  const trimmed = text.trim().replace(",", ".");
  if (trimmed === "") return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value / 100 : null;
}
