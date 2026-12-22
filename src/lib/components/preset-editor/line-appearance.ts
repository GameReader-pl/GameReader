// Editor helpers for `RoiPreset.line_appearance`. Constants and validation
// mirror `gr_core::line_appearance`; the backend stays authoritative.

import type {
  AppearanceMiss,
  LineAppearance,
  LineHeightRange,
  LineMeasurement,
  SubtitleSignal,
} from "#lib/bindings.ts";
import { copySignal, signalModelError } from "./signal-detection-model";

/** Mirrors `gr_core::MAX_APPEARANCE_COLORS`. */
export const MAX_APPEARANCE_COLORS = 8;
/** Mirrors `gr_core::DEFAULT_INK_MIN_RATIO`. */
export const DEFAULT_INK_MIN_RATIO = 0.3;
/** Mirrors `gr_ocr::line_appearance::LEARN_INK_TOLERANCE`: the tolerance a
 *  measured `ink_share` was counted with, so a learned colour sees the same. */
export const LEARN_INK_TOLERANCE = 48;
/** Background colours vary less than anti-aliased text. */
export const LEARN_BACKGROUND_TOLERANCE = 32;
/** A learned height range spans this factor around the measured line, so
 *  lines with and without descenders (`ma` / `gęby`) both pass. */
const HEIGHT_SPREAD = 1.6;

export type AppearanceColorList = "ink" | "background";

export const MISS_LABELS: Record<AppearanceMiss, string> = {
  ink: "kolor liter",
  background: "kolor tła",
  height: "wysokość liter",
};

function copySignals(signals: SubtitleSignal[] | undefined): SubtitleSignal[] {
  return (signals ?? []).map(copySignal);
}

/** Deep copy, healing missing fields to the Rust defaults. */
export function copyLineAppearance(
  appearance: LineAppearance | null | undefined,
): LineAppearance | null {
  if (!appearance) return null;
  return {
    ink: appearance.ink
      ? {
          colors: copySignals(appearance.ink.colors),
          min_ratio: appearance.ink.min_ratio ?? DEFAULT_INK_MIN_RATIO,
        }
      : null,
    background: appearance.background
      ? { colors: copySignals(appearance.background.colors) }
      : null,
    height: appearance.height ? { ...appearance.height } : null,
  };
}

/** What turning the check on starts with: the text colour condition, white
 *  — the most common subtitle colour — for the author to sample or learn. */
export function defaultLineAppearance(): LineAppearance {
  return {
    ink: {
      colors: [{ color: [255, 255, 255], tolerance: LEARN_INK_TOLERANCE }],
      min_ratio: DEFAULT_INK_MIN_RATIO,
    },
    background: null,
    height: null,
  };
}

/** Number of conditions that can reject a line — mirrors `is_active`. */
export function activeConditionCount(appearance: LineAppearance | null | undefined): number {
  if (!appearance) return 0;
  return (
    ((appearance.ink?.colors ?? []).length > 0 ? 1 : 0) +
    ((appearance.background?.colors ?? []).length > 0 ? 1 : 0) +
    (appearance.height ? 1 : 0)
  );
}

/** Mirrors `LineAppearance::validate` plus the rotate check in
 *  `RoiPreset::validate`. */
export function lineAppearanceError(
  appearance: LineAppearance | null | undefined,
  rotates: boolean,
): string | null {
  if (!appearance) return null;
  const ink = appearance.ink;
  if (ink) {
    const ratio = ink.min_ratio ?? DEFAULT_INK_MIN_RATIO;
    if (!Number.isFinite(ratio) || ratio <= 0 || ratio > 1) {
      return "udział koloru liter musi być w zakresie (0, 1]";
    }
  }
  for (const [list, label] of [
    [ink?.colors, "liter"],
    [appearance.background?.colors, "tła"],
  ] as const) {
    const colors = list ?? [];
    if (colors.length > MAX_APPEARANCE_COLORS) {
      return `najwyżej ${MAX_APPEARANCE_COLORS} kolorów ${label}`;
    }
    const modelError = colors.map(signalModelError).find((e) => e !== null);
    if (modelError) return `kolor ${label}: ${modelError}`;
  }
  const height = appearance.height;
  if (height) {
    const inUnit = (v: number | null) => v !== null && Number.isFinite(v) && v >= 0 && v <= 1;
    if (!inUnit(height.min_ratio) || !inUnit(height.max_ratio)) {
      return "wysokość liter musi być w zakresie 0–100% obszaru";
    }
    if ((height.min_ratio ?? 0) > (height.max_ratio ?? 0)) {
      return "minimalna wysokość liter nie może przekraczać maksymalnej";
    }
  }
  if (rotates && activeConditionCount(appearance) > 0) {
    return "filtr wyglądu linii nie działa z obrotem obrazu";
  }
  return null;
}

function covers(signal: SubtitleSignal, color: readonly number[]): boolean {
  return signal.color.every((c, i) => Math.abs(c - color[i]) <= signal.tolerance);
}

function withColor(
  colors: SubtitleSignal[] | undefined,
  color: [number, number, number],
  tolerance: number,
): SubtitleSignal[] {
  const list = copySignals(colors);
  if (list.some((signal) => covers(signal, color)) || list.length >= MAX_APPEARANCE_COLORS) {
    return list;
  }
  return [...list, { color: [...color] as [number, number, number], tolerance }];
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function widenedHeight(
  current: LineHeightRange | null | undefined,
  measured: number,
): LineHeightRange {
  const min = round3(Math.max(0, measured / HEIGHT_SPREAD));
  const max = round3(Math.min(1, measured * HEIGHT_SPREAD));
  if (!current) return { min_ratio: min, max_ratio: max };
  return {
    min_ratio: Math.min(current.min_ratio ?? min, min),
    max_ratio: Math.max(current.max_ratio ?? max, max),
  };
}

/**
 * Teaches the check that a correctly read subtitle line looks like
 * `measured`. Repeated on several lines — a bright and a dark scene, an HDR
 * and an SDR capture — it only ever widens what passes:
 *
 * - its text colour is added (when no existing colour covers it), and the
 *   required share is lowered so this line passes with margin;
 * - the height range grows to include it;
 * - its background colour is added only when the background condition is
 *   already on, because subtitles without a box show the scene there.
 */
export function learnFromLine(
  current: LineAppearance | null | undefined,
  measured: LineMeasurement,
): LineAppearance {
  const base = copyLineAppearance(current) ?? { ink: null, background: null, height: null };
  const share = measured.ink_share ?? 0;
  const learnedRatio = round3(Math.min(0.9, Math.max(0.05, share * 0.6)));
  const currentRatio = base.ink?.min_ratio ?? DEFAULT_INK_MIN_RATIO;
  const ink = {
    colors: withColor(base.ink?.colors, measured.ink_color, LEARN_INK_TOLERANCE),
    min_ratio: current?.ink ? Math.min(currentRatio, learnedRatio) : learnedRatio,
  };
  const background = base.background
    ? {
        colors: withColor(base.background.colors, measured.background, LEARN_BACKGROUND_TOLERANCE),
      }
    : null;
  return {
    ink,
    background,
    height: widenedHeight(base.height, measured.height_ratio ?? 0),
  };
}
