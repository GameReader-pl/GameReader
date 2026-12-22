// Ready-made pipelines the image step offers. Each returns a fresh array of
// steps so callers can mutate freely.

import type { PreprocessingStep } from "#lib/bindings.ts";

export type PipelineTemplate = {
  id: string;
  label: string;
  blurb: string;
  steps: () => PreprocessingStep[];
};

export const TEMPLATES: PipelineTemplate[] = [
  {
    id: "none",
    label: "Bez obróbki",
    blurb: "Aplikacja czyta obraz taki, jaki jest w grze. Zacznij od tego.",
    steps: () => [],
  },
  {
    id: "ocr-standard",
    label: "Małe litery",
    blurb: "Powiększa drobny tekst i zamienia obraz na czarno-biały.",
    steps: () => [
      { kind: "grayscale" },
      {
        kind: "resize",
        mode: { mode: "auto", min_width: 128, min_height: 32 },
        interpolation: "bicubic",
      },
      { kind: "threshold", method: { method: "otsu" }, invert: false },
    ],
  },
  {
    id: "noisy-source",
    label: "Zaszumiony obraz",
    blurb: "Usuwa kropki i ślady kompresji, np. z karty przechwytującej.",
    steps: () => [
      { kind: "grayscale" },
      { kind: "median_denoise", radius: 1 },
      { kind: "threshold", method: { method: "adaptive", block_radius: 8, c: 5 }, invert: false },
    ],
  },
  {
    id: "thin-text",
    label: "Cienkie litery",
    blurb: "Pogrubia litery, które znikają lub się rwą.",
    steps: () => [
      { kind: "grayscale" },
      { kind: "threshold", method: { method: "otsu" }, invert: false },
      { kind: "morphology", op: "dilate", norm: "l_inf", radius: 1 },
    ],
  },
  {
    id: "light-on-dark",
    label: "Jasne litery na ciemnym tle",
    blurb: "Odwraca jasność, aby litery były czarne na białym.",
    steps: () => [
      { kind: "grayscale" },
      { kind: "threshold", method: { method: "otsu" }, invert: true },
    ],
  },
];

/** JSON with sorted keys: a loaded preset may order a step's fields its own way. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, v: unknown) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => a.localeCompare(b)))
      : v,
  );
}

/** The template these steps equal, or `null` for the author's own set. */
export function matchingTemplate(steps: readonly PreprocessingStep[]): PipelineTemplate | null {
  const key = canonical(steps);
  return TEMPLATES.find((template) => canonical(template.steps()) === key) ?? null;
}
