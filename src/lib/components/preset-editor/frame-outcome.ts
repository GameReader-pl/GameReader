// What one screenshot's test result means for the author, and which section
// fixes it. Shared by the single read under the screenshot and the final test.

import type { RoiPreviewResult } from "#lib/bindings.ts";
import type { SectionId } from "./editor-sections";
import type { FrameLabel, VerifyResult } from "./preset-editor-state.svelte";

export type Repair = { section: SectionId; label: string };

type Rejection = {
  blocked: boolean;
  reason: RoiPreviewResult["rejected_reason"];
  appearanceRejected: boolean;
};

/** The section that owns the rule which removed the text, if any did. */
export function repairFor({ blocked, reason, appearanceRejected }: Rejection): Repair | null {
  if (blocked) return { section: "color", label: "Popraw szukane kolory" };
  if (appearanceRejected || reason === "line_appearance") {
    return { section: "filters", label: "Popraw filtr wyglądu" };
  }
  switch (reason) {
    case "center_line":
      return { section: "filters", label: "Popraw filtr położenia" };
    case "speaker_color":
      return { section: "dialogue", label: "Popraw kolory imion" };
    case "low_confidence":
      return { section: "image", label: "Popraw czytelność liter" };
    default:
      return null;
  }
}

export type FrameOutcome = {
  tone: "ok" | "problem" | "neutral";
  text: string;
  repair: Repair | null;
};

/** The parts of a read that decide its verdict. */
type ReadFacts = Pick<
  VerifyResult,
  "ocrError" | "recognizedCount" | "signalBlocked" | "rejectedReason" | "appearanceRejected"
>;

export function frameOutcome(
  result: ReadFacts,
  label: FrameLabel | undefined,
  hasMask: boolean,
): FrameOutcome {
  if (result.ocrError) {
    return { tone: "problem", text: `Błąd odczytu: ${result.ocrError}`, repair: null };
  }
  const read = result.recognizedCount > 0;
  if (label === "text") {
    if (read) return { tone: "ok", text: "Napis odczytany", repair: null };
    const repair = repairFor({
      blocked: result.signalBlocked,
      reason: result.rejectedReason,
      appearanceRejected: result.appearanceRejected,
    });
    return {
      tone: "problem",
      text: "Nie odczytano napisu",
      repair: repair ?? { section: "area", label: "Popraw obszar" },
    };
  }
  if (label === "no_text") {
    if (!read) return { tone: "ok", text: "Nic nie odczytano, tak ma być", repair: null };
    return {
      tone: "problem",
      text: "Odczytano zbędny tekst",
      repair: hasMask
        ? { section: "filters", label: "Odrzuć zbędny tekst" }
        : { section: "color", label: "Ustaw szukane kolory" },
    };
  }
  return { tone: "neutral", text: read ? "Odczytano tekst" : "Brak tekstu", repair: null };
}

/** The verdict of the read shown beside the screenshot, before any test. */
export function readOutcome(
  result: RoiPreviewResult,
  label: FrameLabel | undefined,
  hasMask: boolean,
): FrameOutcome {
  return frameOutcome(
    {
      ocrError: result.ocr_error ?? null,
      recognizedCount: result.recognized.length,
      signalBlocked: result.signal_blocked,
      rejectedReason: result.rejected_reason,
      appearanceRejected: (result.appearance_rejected ?? []).length > 0,
    },
    label,
    hasMask,
  );
}
