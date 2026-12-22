// Editor-side model of `SubtitleDetectionConfig.variants`: seeding, keeping
// term signal indices valid when signals are removed, validation that mirrors gr-core's `validate_variants`, and the legacy floor
// an app that predates variants falls back to.
import type { MaskTerm, MaskVariant, SubtitleDetectionConfig } from "#lib/bindings.ts";

/** Mirrors `gr_core::MAX_MASK_VARIANTS` / `MAX_MASK_TERMS` / `MAX_VARIANT_SIGNALS`. */
export const MAX_MASK_VARIANTS = 8;
export const MAX_MASK_TERMS = 8;
export const MAX_VARIANT_SIGNALS = 64;

/** Default text floor for a new term: half a percent of the ROI. */
export const DEFAULT_TERM_MIN_RATIO = 0.005;

export function hasVariants(cfg: Pick<SubtitleDetectionConfig, "variants">): boolean {
  return (cfg.variants ?? []).length > 0;
}

export function copyVariants(variants: readonly MaskVariant[]): MaskVariant[] {
  return variants.map((v) => ({
    terms: v.terms.map((t) => {
      const term: MaskTerm = { signals: [...t.signals], min_ratio: t.min_ratio };
      if (t.max_ratio != null) term.max_ratio = t.max_ratio;
      return term;
    }),
  }));
}

/**
 * Keeps the fields an app without variants reads permissive: `any` and the
 * smallest term floor. Every variant that holds implies the union of all
 * signals reaches that floor, so the older gate only lets more frames
 * through. `withLegacyFloor` turns the ratio into `min_signal_pixels` on save.
 */
export function withVariantLegacyFloor(cfg: SubtitleDetectionConfig): SubtitleDetectionConfig {
  const floors = (cfg.variants ?? []).flatMap((v) => v.terms.map((t) => t.min_ratio ?? 0));
  if (floors.length === 0) return cfg;
  return { ...cfg, combinator: "any", min_ratio: Math.min(...floors) };
}

/**
 * First variants for a mask switching to them: one variant whose terms are
 * the existing signals, each needing the mask's current floor — the `all`
 * rule spelled as a variant, ready to be split into styles.
 */
export function seedVariants(cfg: SubtitleDetectionConfig, roiArea: number | null): MaskVariant[] {
  const signals = cfg.signals ?? [];
  const floor =
    cfg.min_ratio ??
    (roiArea ? Math.min(1, cfg.min_signal_pixels / roiArea) : DEFAULT_TERM_MIN_RATIO);
  const ratio = Number(floor.toFixed(5));
  const count = Math.max(1, Math.min(signals.length, MAX_MASK_TERMS));
  return [
    {
      terms: Array.from({ length: count }, (_, i) => ({ signals: [i], min_ratio: ratio })),
    },
  ];
}

/**
 * The variants after signal `removed` is deleted: later indices shift down,
 * terms left without signals are dropped and so are variants left without
 * terms.
 */
export function removeSignalFromVariants(
  variants: readonly MaskVariant[],
  removed: number,
): MaskVariant[] {
  const next: MaskVariant[] = [];
  for (const v of copyVariants(variants)) {
    const terms = v.terms
      .map((t) => ({
        ...t,
        signals: t.signals.filter((s) => s !== removed).map((s) => (s > removed ? s - 1 : s)),
      }))
      .filter((t) => t.signals.length > 0);
    if (terms.length > 0) next.push({ terms });
  }
  return next;
}

function isShare(value: number | null | undefined, allowZero: boolean): boolean {
  return (
    value != null && Number.isFinite(value) && value <= 1 && (allowZero ? value >= 0 : value > 0)
  );
}

/** Polish message for the first rule `validate_variants` would reject, else `null`. */
export function variantsError(cfg: SubtitleDetectionConfig): string | null {
  const variants = cfg.variants ?? [];
  if (variants.length === 0) return null;
  const signalCount = (cfg.signals ?? []).length;
  if (variants.length > MAX_MASK_VARIANTS) return `najwyżej ${MAX_MASK_VARIANTS} wariantów`;
  if (signalCount > MAX_VARIANT_SIGNALS) {
    return `warianty obsługują najwyżej ${MAX_VARIANT_SIGNALS} kolory`;
  }
  for (const [v, variant] of variants.entries()) {
    const where = `wariant ${v + 1}`;
    if (variant.terms.length === 0) return `${where} nie ma warunków`;
    if (variant.terms.length > MAX_MASK_TERMS) {
      return `${where} ma więcej niż ${MAX_MASK_TERMS} warunków`;
    }
    for (const [t, term] of variant.terms.entries()) {
      const at = `${where}, warunek ${t + 1}`;
      if (term.signals.length === 0) return `${at}: wybierz co najmniej jeden kolor`;
      if (term.signals.some((s) => s < 0 || s >= signalCount)) {
        return `${at}: wskazuje nieistniejący kolor`;
      }
      if (!isShare(term.min_ratio, true)) return `${at}: minimum musi mieścić się w 0–100% obszaru`;
      if (term.max_ratio != null) {
        if (!isShare(term.max_ratio, false)) {
          return `${at}: maksimum musi być większe od 0% i najwyżej 100% obszaru`;
        }
        if (term.max_ratio < (term.min_ratio ?? 0)) return `${at}: maksimum jest poniżej minimum`;
      }
    }
  }
  return null;
}
