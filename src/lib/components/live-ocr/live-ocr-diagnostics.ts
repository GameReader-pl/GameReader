// Polish wording for the live OCR preview's per-frame diagnostics: which stage
// decided the frame, why each line was kept or dropped, and which preset field
// or threshold to change. Pure functions so the panel and the history share
// one vocabulary.
import type {
  FrameVerdict,
  LineDiagnostic,
  LineVerdict,
  SignalDiagnostics,
  SubtitleDetectionConfig,
} from "#lib/bindings.ts";
import { rejectReason } from "#lib/components/preset-editor/signal-verdict.ts";

/** How a frame or line reads at a glance. */
export type Tone = "ok" | "wait" | "drop";

export interface Explanation {
  /** Short label, e.g. `Za krótkie`. */
  label: string;
  /** The measured value against the threshold it missed. */
  detail: string;
  /** Where to fix it: a preset JSON field or a workbench threshold. */
  fix: string | null;
  tone: Tone;
}

/** `n.toFixed(digits)`, or `—` for a value the backend exported as `null`
 * (a NaN float). */
export const fixed = (n: number | null, digits = 3): string =>
  n === null ? "—" : n.toFixed(digits);

const share = (value: number | null) =>
  value === null ? "—" : `${(value * 100).toLocaleString("pl-PL", { maximumFractionDigits: 1 })}%`;

const MISS: Record<"ink" | "background" | "height", { detail: string; fix: string }> = {
  ink: {
    detail: "za mało tuszu w kolorze tekstu napisów",
    fix: "line_appearance.ink (colors, min_ratio)",
  },
  background: {
    detail: "tło nie pasuje do żadnego koloru tła napisów",
    fix: "line_appearance.background.colors",
  },
  height: {
    detail: "wysokość linii poza dozwolonym zakresem",
    fix: "line_appearance.height",
  },
};

/** Why one line was kept or dropped. `confidence` is the line's own reading. */
export function explainLine(verdict: LineVerdict, confidence: number | null): Explanation {
  switch (verdict.kind) {
    case "kept":
      return { label: "Przepuszczona", detail: "przeszła wszystkie filtry", fix: null, tone: "ok" };
    case "center_line":
      return {
        label: "Poza pasem położenia",
        detail: `linia zajmuje ${share(verdict.left)}–${share(verdict.right)} szerokości i nie nachodzi na żaden włączony pas`,
        fix: "center_line_filter.bands",
        tone: "drop",
      };
    case "too_short":
      return {
        label: "Za krótka",
        detail: `${verdict.chars} zn. < minimum ${verdict.min}`,
        fix: "Progi → Min. długość tekstu",
        tone: "drop",
      };
    case "low_confidence":
      return {
        label: "Niepewny odczyt",
        detail: `pewność ${fixed(confidence)} < próg ${fixed(verdict.threshold)}`,
        fix: "Progi → Próg pewności (lub preprocessing ROI)",
        tone: "drop",
      };
    case "speaker_color":
      return {
        label: "Kolor mówcy",
        detail: "linia narysowana w kolorze imienia mówcy",
        fix: "speaker_label.line_color",
        tone: "drop",
      };
    case "line_appearance": {
      const miss = verdict.miss ? MISS[verdict.miss] : null;
      return {
        label: "Wygląd linii",
        detail: miss?.detail ?? "nie wygląda jak napis",
        fix: miss?.fix ?? "line_appearance",
        tone: "drop",
      };
    }
    case "unreadable":
      return {
        label: "Nieczytelna",
        detail: "wykryto tekst, ale odczyt jest pusty",
        fix: "preprocessing ROI",
        tone: "drop",
      };
  }
}

/** The signal mask's own reason, in the preset editor's words. */
function signalReason(
  signal: SignalDiagnostics | null,
  perSignal: number[],
  cfg: SubtitleDetectionConfig | null,
): string {
  if (!signal || !cfg) return "za mało pikseli w kolorach napisów";
  return rejectReason(signal, perSignal, cfg) ?? "maska przepuściła klatkę";
}

/** Context a frame explanation may need beyond the verdict. */
export interface FrameContext {
  signal: SignalDiagnostics | null;
  perSignal: number[];
  signalConfig: SubtitleDetectionConfig | null;
  replayed: boolean;
}

/** Which stage decided the frame, and what to change about it. */
export function explainFrame(verdict: FrameVerdict, context: FrameContext): Explanation {
  const replayNote = context.replayed
    ? " (odczyt z poprzedniej klatki — ramki tekstu bez zmian)"
    : "";
  switch (verdict.kind) {
    case "signal_mask":
      return {
        label: "Maska sygnału odrzuciła klatkę",
        detail: signalReason(context.signal, context.perSignal, context.signalConfig),
        fix: "signal_detection (kolory, min_ratio, max_ratio, warianty)",
        tone: "drop",
      };
    case "no_text_detected":
      return {
        label: "Detektor nie znalazł tekstu",
        detail: "po preprocessingu w ROI nie wykryto żadnej linii",
        fix: "rect ROI lub preprocessing",
        tone: "drop",
      };
    case "all_crops_filtered":
      return {
        label: "Wszystkie linie odfiltrowane przed odczytem",
        detail: "filtr wyglądu lub kolor mówcy usunął każdą wykrytą linię",
        fix: "line_appearance / speaker_label.line_color",
        tone: "drop",
      };
    case "all_lines_rejected":
      return {
        label: "Wszystkie linie odrzucone",
        detail: `żadna linia nie przeszła filtrów — szczegóły przy liniach${replayNote}`,
        fix: null,
        tone: "drop",
      };
    case "emitted":
      return {
        label: verdict.count === 1 ? "Wyemitowano napis" : `Wyemitowano ${verdict.count} napisy`,
        detail: `napis trafiłby do dopasowania w paczce${replayNote}`,
        fix: null,
        tone: "ok",
      };
    case "awaiting_confirmation":
      return {
        label: "Czeka na potwierdzenie",
        detail: `nowa linia odczytana w ${verdict.seen} z ${verdict.needed} kolejnych klatek`,
        fix: "stable_frames w ustawieniach OCR",
        tone: "wait",
      };
    case "already_emitted":
      return {
        label: "Już wyemitowano",
        detail: `ta sama linia wciąż na ekranie — nie jest emitowana ponownie${replayNote}`,
        fix: null,
        tone: "wait",
      };
    case "duplicate":
      return {
        label: "Powtórka zablokowana",
        detail: `identyczny odczyt wyemitowano w ciągu ostatnich ${verdict.window_ms / 1000} s`,
        fix: null,
        tone: "wait",
      };
    case "no_transition":
      return {
        label: "Brak emisji",
        detail: `linie przeszły filtry, ale debounce niczego nie wyemitował${replayNote}`,
        fix: null,
        tone: "wait",
      };
  }
}

/** Display text of a line, with the stripped speaker label when there was one. */
export function lineText(line: LineDiagnostic): string {
  return line.text_unstripped && line.text_unstripped !== line.text
    ? `${line.text}  ⟵ ${line.text_unstripped}`
    : line.text;
}

export const TONE_CLASS: Record<Tone, string> = {
  ok: "text-success",
  wait: "text-warning",
  drop: "text-destructive",
};
