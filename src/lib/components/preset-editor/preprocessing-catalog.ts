// Single source of truth for the preprocessing pipeline UI.
//
// Each step `kind` has exactly one catalog entry describing its Polish label,
// category, icon, a one-line blurb, its default value, and a **dynamic** list
// of parameter fields (dynamic because `threshold`/`resize` expose different
// fields per selected variant). The pipeline builder renders every control
// generically from this data — adding a new operation is a single entry here
// plus the matching backend arm in `gr-core::PreprocessingStep`.

import type { Component } from "svelte";
import Baseline from "@lucide/svelte/icons/baseline";
import Contrast from "@lucide/svelte/icons/contrast";
import Sun from "@lucide/svelte/icons/sun";
import Wand2 from "@lucide/svelte/icons/wand-2";
import Droplets from "@lucide/svelte/icons/droplets";
import Sparkles from "@lucide/svelte/icons/sparkles";
import Waves from "@lucide/svelte/icons/waves";
import Binary from "@lucide/svelte/icons/binary";
import Grid2x2 from "@lucide/svelte/icons/grid-2x2";
import Scaling from "@lucide/svelte/icons/scaling";
import RotateCw from "@lucide/svelte/icons/rotate-cw";
import Spline from "@lucide/svelte/icons/spline";
import type { Interpolation, PreprocessingStep } from "#lib/bindings.ts";

export type StepKind = PreprocessingStep["kind"];

export type CategoryId = "tone" | "filter" | "threshold" | "morphology" | "geometry" | "edges";

export const CATEGORIES: { id: CategoryId; label: string }[] = [
  { id: "tone", label: "Ton i kolor" },
  { id: "filter", label: "Rozmycie i wyostrzanie" },
  { id: "threshold", label: "Progowanie" },
  { id: "morphology", label: "Morfologia" },
  { id: "geometry", label: "Geometria" },
  { id: "edges", label: "Krawędzie" },
];

export type Field =
  | {
      key: string;
      type: "slider" | "int";
      label: string;
      min: number;
      max: number;
      step: number;
      unit?: string;
    }
  | { key: string; type: "toggle"; label: string }
  | { key: string; type: "select"; label: string; options: { value: string; label: string }[] };

export type CatalogEntry = {
  kind: StepKind;
  label: string;
  category: CategoryId;
  icon: Component;
  blurb: string;
  /** Fresh default value for this step. */
  defaultStep: () => PreprocessingStep;
  /** Fields to render for the current value (variant-aware). */
  fields: (step: PreprocessingStep) => Field[];
  /** Read a field's current value out of the step. */
  get: (step: PreprocessingStep, key: string) => number | boolean | string;
  /** Return a new step with `key` set to `value` (handles variant switches). */
  set: (
    step: PreprocessingStep,
    key: string,
    value: number | boolean | string,
  ) => PreprocessingStep;
};

// Default get/set for steps whose fields map 1:1 to top-level properties.
const flatGet =
  () =>
  (step: PreprocessingStep, key: string): number | boolean | string =>
    (step as unknown as Record<string, number | boolean | string>)[key];

const flatSet =
  () =>
  (step: PreprocessingStep, key: string, value: number | boolean | string): PreprocessingStep =>
    ({ ...step, [key]: value }) as PreprocessingStep;

const INTERPOLATION_OPTS = [
  { value: "nearest", label: "Najbliższy" },
  { value: "bilinear", label: "Dwuliniowa" },
  { value: "bicubic", label: "Dwusześcienna" },
  { value: "lanczos", label: "Lanczos" },
];

const CATALOG: Record<StepKind, CatalogEntry> = {
  grayscale: {
    kind: "grayscale",
    label: "Skala szarości",
    category: "tone",
    icon: Baseline,
    blurb: "Usuwa kolory. Zacznij od tej operacji, jeśli tło ma wiele barw.",
    defaultStep: () => ({ kind: "grayscale" }),
    fields: () => [],
    get: flatGet(),
    set: flatSet(),
  },
  invert: {
    kind: "invert",
    label: "Negatyw",
    category: "tone",
    icon: Contrast,
    blurb: "Zamienia jasne litery na ciemne i odwraca jasność tła.",
    defaultStep: () => ({ kind: "invert" }),
    fields: () => [],
    get: flatGet(),
    set: flatSet(),
  },
  brightness: {
    kind: "brightness",
    label: "Jasność",
    category: "tone",
    icon: Sun,
    blurb: "Rozjaśnia lub przyciemnia cały obraz.",
    defaultStep: () => ({ kind: "brightness", value: 0 }),
    fields: () => [{ key: "value", type: "int", label: "Wartość", min: -255, max: 255, step: 1 }],
    get: flatGet(),
    set: flatSet(),
  },
  contrast: {
    kind: "contrast",
    label: "Kontrast",
    category: "tone",
    icon: Contrast,
    blurb: "Zwiększ różnicę między literami a tłem, gdy tekst się z nim zlewa.",
    defaultStep: () => ({ kind: "contrast", value: 0 }),
    fields: () => [{ key: "value", type: "slider", label: "Siła", min: -100, max: 100, step: 1 }],
    get: flatGet(),
    set: flatSet(),
  },
  gamma: {
    kind: "gamma",
    label: "Gamma",
    category: "tone",
    icon: Wand2,
    blurb: "Zmieniaj jasność półtonów. Poniżej 1 przyciemnia, powyżej 1 rozjaśnia.",
    defaultStep: () => ({ kind: "gamma", value: 1 }),
    fields: () => [{ key: "value", type: "slider", label: "Gamma", min: 0.1, max: 3, step: 0.05 }],
    get: flatGet(),
    set: flatSet(),
  },
  gaussian_blur: {
    kind: "gaussian_blur",
    label: "Rozmycie Gaussa",
    category: "filter",
    icon: Droplets,
    blurb: "Wygładza drobne zakłócenia. Zbyt mocne rozmycie może zatrzeć cienkie litery.",
    defaultStep: () => ({ kind: "gaussian_blur", sigma: 1 }),
    fields: () => [{ key: "sigma", type: "slider", label: "Sigma", min: 0.1, max: 10, step: 0.1 }],
    get: flatGet(),
    set: flatSet(),
  },
  sharpen: {
    kind: "sharpen",
    label: "Wyostrzanie",
    category: "filter",
    icon: Sparkles,
    blurb: "Podkreśla krawędzie rozmytych liter.",
    defaultStep: () => ({ kind: "sharpen", sigma: 1, threshold: 0 }),
    fields: () => [
      { key: "sigma", type: "slider", label: "Sigma", min: 0.1, max: 10, step: 0.1 },
      { key: "threshold", type: "int", label: "Próg", min: 0, max: 255, step: 1 },
    ],
    get: flatGet(),
    set: flatSet(),
  },
  median_denoise: {
    kind: "median_denoise",
    label: "Odszumianie (mediana)",
    category: "filter",
    icon: Waves,
    blurb: "Usuwa pojedyncze jasne lub ciemne kropki i zachowuje krawędzie liter.",
    defaultStep: () => ({ kind: "median_denoise", radius: 1 }),
    fields: () => [{ key: "radius", type: "int", label: "Promień", min: 1, max: 10, step: 1 }],
    get: flatGet(),
    set: flatSet(),
  },
  threshold: {
    kind: "threshold",
    label: "Progowanie",
    category: "threshold",
    icon: Binary,
    blurb: "Sprowadza obraz do czerni i bieli. Użyj progu adaptacyjnego przy nierównym tle.",
    defaultStep: () => ({
      kind: "threshold",
      method: { method: "fixed", value: 128 },
      invert: false,
    }),
    fields: (step) => {
      const method = step.kind === "threshold" ? step.method.method : "fixed";
      const base: Field[] = [
        {
          key: "method",
          type: "select",
          label: "Metoda",
          options: [
            { value: "fixed", label: "Stały próg" },
            { value: "otsu", label: "Otsu (auto)" },
            { value: "adaptive", label: "Adaptacyjny" },
          ],
        },
      ];
      if (method === "fixed") {
        base.push({ key: "value", type: "slider", label: "Próg", min: 0, max: 255, step: 1 });
      } else if (method === "adaptive") {
        base.push({
          key: "block_radius",
          type: "int",
          label: "Promień okna",
          min: 1,
          max: 50,
          step: 1,
        });
        base.push({ key: "c", type: "int", label: "Offset C", min: -50, max: 50, step: 1 });
      }
      base.push({ key: "invert", type: "toggle", label: "Odwróć (biały tekst)" });
      return base;
    },
    get: (step, key) => {
      if (step.kind !== "threshold") return 0;
      if (key === "invert") return step.invert;
      if (key === "method") return step.method.method;
      const m = step.method as Record<string, number | string>;
      return m[key] ?? 0;
    },
    set: (step, key, value) => {
      if (step.kind !== "threshold") return step;
      if (key === "invert") return { ...step, invert: Boolean(value) };
      if (key === "method") {
        const method =
          value === "otsu"
            ? ({ method: "otsu" } as const)
            : value === "adaptive"
              ? ({ method: "adaptive", block_radius: 8, c: 5 } as const)
              : ({ method: "fixed", value: 128 } as const);
        return { ...step, method };
      }
      return { ...step, method: { ...step.method, [key]: Number(value) } };
    },
  },
  morphology: {
    kind: "morphology",
    label: "Morfologia",
    category: "morphology",
    icon: Grid2x2,
    blurb: "Pogrubia, zwęża lub łączy fragmenty liter po progowaniu.",
    defaultStep: () => ({ kind: "morphology", op: "dilate", norm: "l_inf", radius: 1 }),
    fields: () => [
      {
        key: "op",
        type: "select",
        label: "Operacja",
        options: [
          { value: "erode", label: "Erozja" },
          { value: "dilate", label: "Dylatacja" },
          { value: "open", label: "Otwarcie" },
          { value: "close", label: "Zamknięcie" },
        ],
      },
      {
        key: "norm",
        type: "select",
        label: "Element",
        options: [
          { value: "l1", label: "Romb (L1)" },
          { value: "l_inf", label: "Kwadrat (L∞)" },
        ],
      },
      { key: "radius", type: "int", label: "Promień", min: 1, max: 10, step: 1 },
    ],
    get: flatGet(),
    set: flatSet(),
  },
  resize: {
    kind: "resize",
    label: "Skalowanie",
    category: "geometry",
    icon: Scaling,
    blurb: "Powiększ mały tekst przed odczytem lub ustaw rozmiar obrazu.",
    defaultStep: () => ({
      kind: "resize",
      mode: { mode: "auto", min_width: 128, min_height: 32 },
      interpolation: "bicubic",
    }),
    fields: (step) => {
      const mode = step.kind === "resize" ? step.mode.mode : "auto";
      const base: Field[] = [
        {
          key: "mode",
          type: "select",
          label: "Tryb",
          options: [
            { value: "auto", label: "Auto (min.)" },
            { value: "exact", label: "Dokładny" },
            { value: "scale", label: "Mnożnik" },
          ],
        },
      ];
      if (mode === "auto") {
        base.push({
          key: "min_width",
          type: "int",
          label: "Min. szerokość",
          min: 1,
          max: 4096,
          step: 1,
          unit: "px",
        });
        base.push({
          key: "min_height",
          type: "int",
          label: "Min. wysokość",
          min: 1,
          max: 4096,
          step: 1,
          unit: "px",
        });
      } else if (mode === "exact") {
        base.push({
          key: "width",
          type: "int",
          label: "Szerokość",
          min: 1,
          max: 4096,
          step: 1,
          unit: "px",
        });
        base.push({
          key: "height",
          type: "int",
          label: "Wysokość",
          min: 1,
          max: 4096,
          step: 1,
          unit: "px",
        });
      } else {
        base.push({
          key: "factor",
          type: "slider",
          label: "Mnożnik",
          min: 0.25,
          max: 4,
          step: 0.05,
          unit: "×",
        });
      }
      base.push({
        key: "interpolation",
        type: "select",
        label: "Interpolacja",
        options: INTERPOLATION_OPTS,
      });
      return base;
    },
    get: (step, key) => {
      if (step.kind !== "resize") return 0;
      if (key === "interpolation") return step.interpolation;
      if (key === "mode") return step.mode.mode;
      const m = step.mode as Record<string, number | string>;
      return m[key] ?? 0;
    },
    set: (step, key, value) => {
      if (step.kind !== "resize") return step;
      if (key === "interpolation") return { ...step, interpolation: value as Interpolation };
      if (key === "mode") {
        const mode =
          value === "exact"
            ? ({ mode: "exact", width: 256, height: 64 } as const)
            : value === "scale"
              ? ({ mode: "scale", factor: 2 } as const)
              : ({ mode: "auto", min_width: 128, min_height: 32 } as const);
        return { ...step, mode };
      }
      return { ...step, mode: { ...step.mode, [key]: Number(value) } };
    },
  },
  rotate: {
    kind: "rotate",
    label: "Obrót",
    category: "geometry",
    icon: RotateCw,
    blurb: "Prostuje pochylone napisy. Dodatni kąt obraca obraz w prawo.",
    defaultStep: () => ({ kind: "rotate", degrees: 0 }),
    fields: () => [
      { key: "degrees", type: "slider", label: "Kąt", min: -180, max: 180, step: 1, unit: "°" },
    ],
    get: flatGet(),
    set: flatSet(),
  },
  edge_detect: {
    kind: "edge_detect",
    label: "Wykrywanie krawędzi",
    category: "edges",
    icon: Spline,
    blurb: "Zostawia krawędzie liter i innych elementów obrazu.",
    defaultStep: () => ({ kind: "edge_detect", low: 20, high: 50 }),
    fields: () => [
      { key: "low", type: "slider", label: "Próg dolny", min: 0, max: 255, step: 1 },
      { key: "high", type: "slider", label: "Próg górny", min: 0, max: 255, step: 1 },
    ],
    get: flatGet(),
    set: flatSet(),
  },
};

export function catalogEntry(kind: StepKind): CatalogEntry {
  return CATALOG[kind];
}

export function allEntries(): CatalogEntry[] {
  return Object.values(CATALOG);
}

export function entriesByCategory(category: CategoryId): CatalogEntry[] {
  return allEntries().filter((e) => e.category === category);
}

export function defaultStep(kind: StepKind): PreprocessingStep {
  return CATALOG[kind].defaultStep();
}
