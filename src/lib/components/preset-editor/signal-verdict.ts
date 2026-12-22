// Polish wording for the signal mask's verdict, shared by the OCR read panel,
// the verify results and the inspector.
import type { MaskTerm, SignalDiagnostics, SubtitleDetectionConfig } from "#lib/bindings.ts";
import { formatShare } from "./signal-detection-model";
import { termHolds } from "./signal-mask";

/** The parts of a mask config the wording needs. */
export type MaskGate = Pick<SubtitleDetectionConfig, "combinator" | "variants">;

/** `kolor 2` or `kolory 2 lub 3` for a term's colours. */
export function termSignalsLabel(term: Pick<MaskTerm, "signals">): string {
  const numbers = term.signals.map((s) => s + 1);
  return numbers.length === 1 ? `kolor ${numbers[0]}` : `kolory ${numbers.join(" lub ")}`;
}

/** `3% < 5%`, or pixels when both shares would read the same. */
function compare(count: number, sign: "<" | ">", limit: number, total: number): string {
  const [a, b] = [count, limit].map((n) => formatShare(total > 0 ? n / total : 0));
  return total > 0 && a !== b ? `${a} ${sign} ${b}` : `${count} ${sign} ${limit} px`;
}

/** Short reason a frame was rejected, or `null` when the mask let it through. */
export function rejectReason(
  diagnostics: SignalDiagnostics,
  perSignal: number[],
  gate: MaskGate,
): string | null {
  const verdict = diagnostics.verdict;
  if (verdict.kind === "pass") return null;
  if (verdict.kind === "above_ceiling") {
    const count = perSignal[verdict.signal] ?? 0;
    const ceiling = diagnostics.ceilings[verdict.signal] ?? 0;
    return `kolor ${verdict.signal + 1} zajmuje za dużo (${compare(count, ">", ceiling, diagnostics.total)})`;
  }
  if (verdict.kind === "no_variant") return noVariantReason(diagnostics, gate);
  const floor = diagnostics.floor;
  const weak = gate.combinator === "all" ? perSignal.findIndex((count) => count < floor) : -1;
  const total = diagnostics.total;
  if (weak >= 0)
    return `za mało koloru ${weak + 1} (${compare(perSignal[weak], "<", floor, total)})`;
  return `za mało szukanych kolorów (${compare(diagnostics.union, "<", floor, total)})`;
}

// Names the variant closest to holding (fewest failing terms) and its first
// failing term, so the author sees what to change.
function noVariantReason(diagnostics: SignalDiagnostics, gate: MaskGate): string {
  const variants = diagnostics.variants;
  let best = -1;
  let bestFailing = Infinity;
  variants.forEach((v, i) => {
    const failing = v.terms.filter((t) => !termHolds(t)).length;
    if (failing < bestFailing) {
      best = i;
      bestFailing = failing;
    }
  });
  if (best < 0) return "żaden wariant nie pasuje";
  const termIdx = variants[best].terms.findIndex((t) => !termHolds(t));
  const term = variants[best].terms[termIdx];
  const config = gate.variants?.[best]?.terms[termIdx];
  const who = config ? termSignalsLabel(config) : `warunek ${termIdx + 1}`;
  const why =
    term.count < term.floor
      ? `poniżej minimum (${compare(term.count, "<", term.floor, diagnostics.total)})`
      : `powyżej maksimum (${compare(term.count, ">", term.ceiling ?? 0, diagnostics.total)})`;
  const where = variants.length > 1 ? `najbliżej był wariant ${best + 1}: ` : "";
  return `żaden wariant nie pasuje — ${where}${who} ${why}`;
}

/** `"1 234 px · 1,2% obszaru"` for a pixel count inside a ROI of `total` pixels. */
export function countWithShare(count: number, total: number): string {
  const px = `${count.toLocaleString("pl-PL")} px`;
  return total > 0 ? `${px} · ${formatShare(count / total, 1)} obszaru` : px;
}
