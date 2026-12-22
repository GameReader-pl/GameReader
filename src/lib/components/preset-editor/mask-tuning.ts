// Scores the signal mask against the author's frame labels and suggests a
// floor (and, when the floor alone cannot separate them, per-signal ceilings)
// that lets every "subtitle" frame through and rejects every "no subtitle"
// frame. Works in shares of the ROI so frames of any resolution compare. With
// variants it suggests a floor per term instead (see `suggestVariantFloors`).
import { hasVariants } from "./mask-variants";
import type { MaskGate } from "./signal-verdict";
import type { SignalDiagnostics } from "#lib/bindings.ts";
import type { FrameLabel, VerifyResult } from "./preset-editor-state.svelte";

export type LabelOutcome = "hit" | "miss" | "false_alarm" | "rejected";

export type LabelScore = {
  hits: number;
  misses: number;
  falseAlarms: number;
  rejected: number;
  /** Labelled frames the verify run covered. */
  labelled: number;
};

export type CeilingSuggestion = { signal: number; ratio: number };

export type TuningSuggestion = {
  /** Suggested `min_ratio`; `null` when no floor separates the labels. */
  floorRatio: number | null;
  /** Caps that reject the "no subtitle" frames the floor still lets through. */
  ceilings: CeilingSuggestion[];
  /** With variants: per-term floors instead of `floorRatio`. */
  variants?: VariantTuning;
};

export type VariantTuning = {
  /**
   * Suggested `min_ratio` per variant per term; `null` keeps the current
   * floor (no subtitle frame shows that variant's style).
   */
  termFloors: (number | null)[][];
  /** Subtitle frames no variant's colours all appear on. */
  uncovered: number;
};

function passed(result: VerifyResult): boolean {
  const verdict = result.signalDiagnostics?.verdict;
  return verdict ? verdict.kind === "pass" : !result.signalBlocked;
}

export function labelOutcome(result: VerifyResult, label: FrameLabel): LabelOutcome {
  const through = passed(result);
  if (label === "text") return through ? "hit" : "miss";
  return through ? "false_alarm" : "rejected";
}

export function scoreLabels(
  results: readonly VerifyResult[],
  labels: Readonly<Record<string, FrameLabel>>,
): LabelScore {
  const score: LabelScore = { hits: 0, misses: 0, falseAlarms: 0, rejected: 0, labelled: 0 };
  for (const result of results) {
    const label = labels[result.frameId];
    if (!label) continue;
    score.labelled++;
    const outcome = labelOutcome(result, label);
    if (outcome === "hit") score.hits++;
    else if (outcome === "miss") score.misses++;
    else if (outcome === "false_alarm") score.falseAlarms++;
    else score.rejected++;
  }
  return score;
}

type Sample = { label: FrameLabel; measure: number; shares: number[] };

/** The share the floor is compared against: the union under `any`, the
 *  weakest signal under `all` (each must reach the floor on its own). */
function samplesOf(
  results: readonly VerifyResult[],
  labels: Readonly<Record<string, FrameLabel>>,
  gate: MaskGate,
): Sample[] {
  const samples: Sample[] = [];
  for (const result of results) {
    const label = labels[result.frameId];
    const diagnostics = result.signalDiagnostics;
    if (!label || !diagnostics || diagnostics.total <= 0) continue;
    const shares = result.signalPixelCounts.map((count) => count / diagnostics.total);
    const measure =
      gate.combinator === "any"
        ? diagnostics.union / diagnostics.total
        : shares.length > 0
          ? Math.min(...shares)
          : 0;
    samples.push({ label, measure, shares });
  }
  return samples;
}

function midpoint(low: number, high: number): number {
  return low + (high - low) / 2;
}

/**
 * The minimum for a mask whose author says this frame shows a subtitle: half
 * of the measured share, so shorter lines still pass. `null` when nothing
 * matches, or with variants, whose terms have their own minimums.
 */
export function floorFromFrame(
  gate: MaskGate,
  diagnostics: SignalDiagnostics | null,
  perSignal: readonly number[],
): number | null {
  if (!diagnostics || diagnostics.total <= 0 || hasVariants(gate)) return null;
  const matched =
    gate.combinator === "any" ? diagnostics.union : Math.min(...perSignal, diagnostics.union);
  const floor = Number((matched / diagnostics.total / 2).toFixed(5));
  return floor > 0 ? floor : null;
}

/**
 * `floorFromFrame` for one variant: a minimum per condition, or `null` when a
 * condition matches nothing on this frame.
 */
export function variantFloorsFromFrame(
  diagnostics: SignalDiagnostics | null,
  variant: number,
): number[] | null {
  const terms = diagnostics?.variants[variant]?.terms ?? [];
  if (!diagnostics || diagnostics.total <= 0 || terms.length === 0) return null;
  const floors = terms.map((t) => Number((t.count / diagnostics.total / 2).toFixed(5)));
  return floors.every((floor) => floor > 0) ? floors : null;
}

/**
 * Suggests thresholds from the labelled frames, or `null` when there is not
 * at least one frame of each label with mask diagnostics.
 */
export function suggestThresholds(
  results: readonly VerifyResult[],
  labels: Readonly<Record<string, FrameLabel>>,
  gate: MaskGate,
): TuningSuggestion | null {
  if ((gate.variants ?? []).length > 0) {
    const variants = suggestVariantFloors(results, labels);
    return variants ? { floorRatio: null, ceilings: [], variants } : null;
  }
  const samples = samplesOf(results, labels, gate);
  const text = samples.filter((s) => s.label === "text");
  const noText = samples.filter((s) => s.label === "no_text");
  if (text.length === 0 || noText.length === 0) return null;

  const weakestText = Math.min(...text.map((s) => s.measure));
  if (weakestText <= 0) return { floorRatio: null, ceilings: [] };
  const strongestNoText = Math.max(...noText.map((s) => s.measure));
  if (strongestNoText < weakestText) {
    return { floorRatio: midpoint(strongestNoText, weakestText), ceilings: [] };
  }

  // The floor cannot separate them: keep every subtitle frame (floor just
  // under the weakest one) and cap signals that the leftover scenes flood.
  const floorRatio = weakestText * 0.9;
  const leftovers = noText.filter((s) => s.measure >= floorRatio);
  const signalCount = text[0].shares.length;
  const ceilings: CeilingSuggestion[] = [];
  for (let signal = 0; signal < signalCount; signal++) {
    const textMax = Math.max(...text.map((s) => s.shares[signal] ?? 0));
    const above = leftovers.map((s) => s.shares[signal] ?? 0).filter((share) => share > textMax);
    if (above.length > 0) {
      ceilings.push({ signal, ratio: Math.min(1, midpoint(textMax, Math.min(...above))) });
    }
  }
  return { floorRatio, ceilings };
}

/** Term shares per variant (`[variant][term]`) of one frame's diagnostics. */
type TermShares = number[][];

/**
 * Per-term floors for a mask with variants. A subtitle frame belongs to a
 * variant's style when each of that variant's terms has some pixels on it;
 * each term's floor then keeps all of that style's subtitle frames and sits
 * halfway to the strongest "no subtitle" frame below them. `null` without at
 * least one labelled frame of each kind.
 */
function suggestVariantFloors(
  results: readonly VerifyResult[],
  labels: Readonly<Record<string, FrameLabel>>,
): VariantTuning | null {
  const text: TermShares[] = [];
  const noText: TermShares[] = [];
  for (const result of results) {
    const label = labels[result.frameId];
    const diagnostics = result.signalDiagnostics;
    if (!label || !diagnostics || diagnostics.total <= 0) continue;
    const shares = diagnostics.variants.map((v) => v.terms.map((t) => t.count / diagnostics.total));
    (label === "text" ? text : noText).push(shares);
  }
  if (text.length === 0 || noText.length === 0) return null;

  const variantCount = text[0].length;
  const covers = (frame: TermShares, v: number) => frame[v]?.every((share) => share > 0) ?? false;
  const termFloors: (number | null)[][] = [];
  for (let v = 0; v < variantCount; v++) {
    const style = text.filter((frame) => covers(frame, v));
    const termCount = text[0][v].length;
    const floors: (number | null)[] = [];
    for (let t = 0; t < termCount; t++) {
      if (style.length === 0) {
        floors.push(null);
        continue;
      }
      const weakest = Math.min(...style.map((frame) => frame[v][t]));
      const below = noText.map((frame) => frame[v]?.[t] ?? 0).filter((share) => share < weakest);
      floors.push(midpoint(below.length > 0 ? Math.max(...below) : 0, weakest));
    }
    termFloors.push(floors);
  }
  const uncovered = text.filter((frame) => !frame.some((_, v) => covers(frame, v))).length;
  return { termFloors, uncovered };
}
