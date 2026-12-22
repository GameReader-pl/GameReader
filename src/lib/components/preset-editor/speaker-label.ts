// Editor helpers for `RoiPreset.speaker_label`. Constants and validation
// mirror `gr_core::speaker_label`; the backend stays authoritative.

import type {
  SpeakerLabel,
  SpeakerLabelPattern,
  SpeakerLineColor,
  SubtitleSignal,
} from "#lib/bindings.ts";
import { copySignal, signalModelError } from "./signal-detection-model";

/** Mirrors `gr_core::NAME_PLACEHOLDER`. */
export const NAME_PLACEHOLDER = "{name}";
/** Mirrors `gr_core::MAX_CUSTOM_PATTERNS`. */
export const MAX_CUSTOM_PATTERNS = 8;
/** Mirrors `gr_core::MAX_CUSTOM_PATTERN_LEN`. */
export const MAX_CUSTOM_PATTERN_LEN = 32;
/** Mirrors `gr_core::MAX_LINE_COLORS`. */
export const MAX_LINE_COLORS = 8;
/** Mirrors `gr_core::DEFAULT_LINE_COLOR_MIN_RATIO`. */
export const DEFAULT_LINE_COLOR_MIN_RATIO = 0.02;

/** Built-in patterns in display order. */
export const SPEAKER_PATTERNS: {
  value: SpeakerLabelPattern;
  label: string;
  example: string;
}[] = [
  { value: "colon_prefix", label: "Imię z dwukropkiem", example: "Geralt: Tekst" },
  { value: "bracket_prefix", label: "Imię w nawiasie", example: "[Gorman] Tekst" },
  { value: "name_line", label: "Imię w osobnej linii", example: "EDWARD KENWAY ↵ Tekst" },
];

/**
 * What a newly drawn ROI starts with — mirrors `SpeakerLabel::default`: every
 * pattern off, so nothing is stripped until the author opts in.
 */
export function defaultSpeakerLabel(): SpeakerLabel {
  return {
    patterns: [],
    custom_patterns: [],
    line_color: null,
  };
}

/** The explicit equivalent of a legacy preset's `strip_speaker_prefix`. */
export function legacySpeakerLabel(stripSpeakerPrefix: boolean): SpeakerLabel {
  return {
    patterns: stripSpeakerPrefix ? ["colon_prefix"] : [],
    custom_patterns: [],
    line_color: null,
  };
}

export function defaultLineColor(): SpeakerLineColor {
  return {
    keep: [],
    drop: [],
    min_ratio: DEFAULT_LINE_COLOR_MIN_RATIO,
    trim_inline_labels: false,
  };
}

function copySignals(signals: SubtitleSignal[] | undefined): SubtitleSignal[] {
  return (signals ?? []).map(copySignal);
}

/** Copy so editor state never aliases a wire object, healing missing fields
 *  to the Rust defaults (they are `#[serde(default)]` on that side). */
export function copySpeakerLabel(label: SpeakerLabel | null | undefined): SpeakerLabel | null {
  if (!label) return null;
  const color = label.line_color;
  return {
    patterns: [...(label.patterns ?? [])],
    custom_patterns: [...(label.custom_patterns ?? [])],
    line_color: color
      ? {
          keep: copySignals(color.keep),
          drop: copySignals(color.drop),
          min_ratio: color.min_ratio ?? DEFAULT_LINE_COLOR_MIN_RATIO,
          trim_inline_labels: color.trim_inline_labels ?? false,
        }
      : null,
  };
}

/** The legacy boolean a writer keeps beside `speaker_label`, so an older app
 *  reading the preset still strips the colon form. */
export function legacyStripFlag(label: SpeakerLabel | null, current: boolean): boolean {
  return label ? (label.patterns ?? []).includes("colon_prefix") : current;
}

/** Mirrors `LabelTemplate::parse` + the length cap in `SpeakerLabel::validate`. */
export function customPatternError(pattern: string): string | null {
  if ([...pattern].length > MAX_CUSTOM_PATTERN_LEN) {
    return `Najwyżej ${MAX_CUSTOM_PATTERN_LEN} znaków`;
  }
  const lower = pattern.toLowerCase();
  const at = lower.indexOf(NAME_PLACEHOLDER);
  if (at < 0) return `Zapis musi zawierać ${NAME_PLACEHOLDER}`;
  const after = at + NAME_PLACEHOLDER.length;
  if (lower.indexOf(NAME_PLACEHOLDER, after) >= 0) {
    return `${NAME_PLACEHOLDER} może wystąpić tylko raz`;
  }
  if (pattern.slice(after).trim() === "") {
    return `Po ${NAME_PLACEHOLDER} musi być tekst, np. ] lub :`;
  }
  return null;
}

/** Mirrors `SpeakerLabel::validate` and the rotate check in
 *  `RoiPreset::validate`. */
export function speakerLabelError(
  label: SpeakerLabel | null | undefined,
  rotates: boolean,
): string | null {
  if (!label) return null;
  const patterns = label.custom_patterns ?? [];
  if (patterns.length > MAX_CUSTOM_PATTERNS) {
    return `najwyżej ${MAX_CUSTOM_PATTERNS} własnych wzorców imion`;
  }
  for (const [i, pattern] of patterns.entries()) {
    const error = customPatternError(pattern);
    if (error) return `zapis imienia ${i + 1}: ${error}`;
  }
  const color = label.line_color;
  if (!color) return null;
  const ratio = color.min_ratio ?? DEFAULT_LINE_COLOR_MIN_RATIO;
  if (!Number.isFinite(ratio) || ratio <= 0 || ratio > 1) {
    return "udział koloru musi być w zakresie (0, 1]";
  }
  const colors = (color.keep ?? []).length + (color.drop ?? []).length;
  if (colors > MAX_LINE_COLORS) return `najwyżej ${MAX_LINE_COLORS} kolorów imion`;
  const modelError = [...(color.keep ?? []), ...(color.drop ?? [])]
    .map(signalModelError)
    .find((e) => e !== null);
  if (modelError) return `kolor imion: ${modelError}`;
  if (rotates && colors > 0) {
    return "filtr koloru imion nie działa z obrotem obrazu";
  }
  return null;
}
