// In-memory history of the live OCR preview's decisions: the last
// `HISTORY_LIMIT` emitted or discarded readings with every detail needed to
// debug a preset.json (verdicts, thresholds, signal figures, the ROI capture).
// Consecutive identical decisions collapse into one entry with a repeat count,
// so a subtitle held on screen for ten seconds does not flush the history.
import type {
  FrameDiagnostics,
  LineDiagnostic,
  OcrSettings,
  PreviewResult,
  SignalDiagnostics,
} from "#lib/bindings.ts";

export const HISTORY_LIMIT = 100;

const isoTime = (ms: number): string => new Date(ms).toISOString();

/** `emitted`: a subtitle went out. `discarded`: text was read but held back
 * or dropped. `empty`: the frame was dropped before any text was read. */
export type HistoryKind = "emitted" | "discarded" | "empty";

export interface HistoryContext {
  presetName: string;
  roiName: string;
  settings: OcrSettings;
}

export interface HistoryEntry extends HistoryContext {
  id: number;
  kind: HistoryKind;
  /** ISO time of the first frame with this decision. */
  firstAt: string;
  /** ISO time of the latest frame with this decision. */
  lastAt: string;
  /** Consecutive frames collapsed into this entry. */
  frames: number;
  diagnostics: FrameDiagnostics;
  /** The texts the frame emitted. */
  emitted: string[];
  signal: SignalDiagnostics | null;
  perSignal: number[];
  /** Base64 PNG of the raw ROI capture of the latest frame. */
  capturedPng: string;
}

const EMPTY_DIAGNOSTICS: FrameDiagnostics = {
  verdict: { kind: "no_transition" },
  lines: [],
  recognition_replayed: false,
};

function kindOf(diagnostics: FrameDiagnostics, emitted: string[]): HistoryKind {
  if (emitted.length > 0) return "emitted";
  return diagnostics.lines.some((l) => l.text.trim()) ? "discarded" : "empty";
}

// Identity of a decision for collapsing: verdict + what was read + settings.
// Per-frame noise (timings, signal counts, the capture) is deliberately left
// out; the entry keeps the latest of those.
function signatureOf(entry: Omit<HistoryEntry, "id" | "firstAt" | "lastAt" | "frames">): string {
  const lines = entry.diagnostics.lines.map((l: LineDiagnostic) => [l.text, l.verdict]);
  return JSON.stringify([
    entry.presetName,
    entry.roiName,
    entry.settings,
    entry.diagnostics.verdict,
    entry.emitted,
    lines,
  ]);
}

export class OcrHistory {
  entries = $state<HistoryEntry[]>([]);
  #nextId = 1;
  #lastSignature: string | null = null;

  /** Record one preview frame; returns the entry it landed in. */
  record(result: PreviewResult, context: HistoryContext, now: number = Date.now()): HistoryEntry {
    const diagnostics = result.diagnostics ?? EMPTY_DIAGNOSTICS;
    const emitted = (result.recognized ?? []).map((l) => l.text);
    const draft = {
      ...context,
      settings: { ...context.settings },
      kind: kindOf(diagnostics, emitted),
      diagnostics,
      emitted,
      signal: result.signal_diagnostics ?? null,
      perSignal: result.signal_pixel_counts ?? [],
      capturedPng: result.captured_png ?? "",
    };
    const at = isoTime(now);
    const signature = signatureOf(draft);
    const last = this.entries[0];
    if (last && signature === this.#lastSignature) {
      const merged: HistoryEntry = { ...last, ...draft, lastAt: at, frames: last.frames + 1 };
      this.entries[0] = merged;
      return merged;
    }
    const entry: HistoryEntry = {
      ...draft,
      id: this.#nextId++,
      firstAt: at,
      lastAt: at,
      frames: 1,
    };
    this.#lastSignature = signature;
    this.entries = [entry, ...this.entries].slice(0, HISTORY_LIMIT);
    return entry;
  }

  clear(): void {
    this.entries = [];
    this.#lastSignature = null;
  }

  /** The history as pretty JSON, oldest first. Captures are left out unless
   * `withImages`, since 100 PNGs make the text unwieldy to paste. */
  toJson(withImages = false): string {
    const rows = [...this.entries]
      .reverse()
      .map(({ capturedPng, ...rest }) => (withImages ? { ...rest, capturedPng } : rest));
    return JSON.stringify(rows, null, 2);
  }
}

/** Shared for the app run, so leaving the page does not lose the history. */
export const liveOcrHistory = new OcrHistory();
