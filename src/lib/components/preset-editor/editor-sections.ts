// The settings of one area, grouped by what the author wants to change. The
// groups have no order: any of them can be opened, or left alone, at any time.

import { countLabel } from "#lib/utils/format.ts";
import { activeConditionCount } from "./line-appearance";
import type { PresetEditorState } from "./preset-editor-state.svelte";

export type SectionId = "area" | "color" | "image" | "filters" | "dialogue";

export type EditorSection = {
  id: SectionId;
  label: string;
  /** When the author needs it; shown while nothing is set. */
  hint: string;
  /** What the controls cannot say themselves. Quotes button labels. */
  tips: string[];
};

export const EDITOR_SECTIONS: EditorSection[] = [
  {
    id: "area",
    label: "Ramka",
    hint: "Aplikacja czyta tylko to, co jest w ramce.",
    tips: [
      "Przeciągnij po zrzucie obok ramki, aby narysować ją od nowa. Ciągnąc za środek, przesuniesz ją, a za rogi zmienisz rozmiar.",
      "Zostaw miejsce na dwie lub trzy linie napisu.",
      "Omiń mapę i liczniki. Im mniej zbędnych rzeczy w ramce, tym mniej pomyłek.",
    ],
  },
  {
    id: "image",
    label: "Obraz",
    hint: "Gdy aplikacja gubi lub myli litery.",
    tips: [
      "Wybierz gotowy zestaw i przesuń suwak na zrzucie. Litery mają być wyraźne, a tło jednolite.",
      "Odczytaj tekst ponownie. Jeśli jest gorzej, wróć do „Bez obróbki”.",
    ],
  },
  {
    id: "color",
    label: "Kolor",
    hint: "Gdy aplikacja czyta coś, choć nie ma napisu.",
    tips: [
      "Na zrzucie z napisem kliknij „Pobierz kolor ze zrzutu”, a potem wnętrze litery.",
      "Jeśli napisy mają własne tło, pobierz też jego kolor i wybierz „Wszystkie kolory”.",
      "Na tym samym zrzucie kliknij „Ustaw na podstawie zrzutu”, a potem przejdź na zrzut bez napisu. Aplikacja powinna go pominąć.",
      "Nie używaj maski, jeśli napisy często zmieniają kolor.",
    ],
  },
  {
    id: "filters",
    label: "Zbędny tekst",
    hint: "Gdy oprócz napisów czyta szyldy lub liczniki.",
    tips: [
      "Odczytaj tekst i przy napisie kliknij „To jest napis”. Aplikacja pominie linie, które wyglądają inaczej.",
      "Powtórz to na jasnej i na ciemnej scenie.",
      "Jeśli zbędny tekst jest zawsze z boku, włącz filtr położenia.",
    ],
  },
  {
    id: "dialogue",
    label: "Dialogi",
    hint: "Gdy gra pokazuje imiona lub kilka kwestii naraz.",
    tips: [
      "Paczka głosowa zwykle zawiera same kwestie. Usuń imię mówcy, aby aplikacja znalazła właściwe nagranie.",
      "Włącz taki zapis imienia, jaki widać na zrzucie, i odczytaj tekst. Powinna zostać sama kwestia.",
    ],
  },
];

/** Enabled speaker-label rules of the active area. */
export function speakerRuleCount(editor: PresetEditorState): number {
  const roi = editor.activeRoi;
  if (!roi) return 0;
  const label = roi.speaker_label;
  if (!label) return roi.strip_speaker_prefix ? 1 : 0;
  return (
    (label.patterns ?? []).length +
    (label.custom_patterns ?? []).length +
    (label.line_color ? 1 : 0)
  );
}

/** What the section holds right now, or `null` when nothing is set. */
export function sectionSummary(editor: PresetEditorState, id: SectionId): string | null {
  const roi = editor.activeRoi;
  if (!roi) return null;
  switch (id) {
    case "area": {
      if (editor.areaUnplaced) return null;
      const percent = (value: number | null | undefined) => `${Math.round((value ?? 0) * 100)}%`;
      return `${percent(roi.rect.width)} szerokości i ${percent(roi.rect.height)} wysokości ekranu`;
    }
    case "color": {
      if (!roi.signal_detection) return null;
      const colors = (roi.signal_detection.signals ?? []).length;
      return colors > 0 ? countLabel(colors, "kolor", "kolory", "kolorów") : "Dodaj kolor do maski";
    }
    case "image": {
      const steps = roi.pipeline.filter((s) => s.enabled).length;
      return steps > 0 ? countLabel(steps, "operacja", "operacje", "operacji") : null;
    }
    case "filters": {
      const names = [
        activeConditionCount(roi.line_appearance) > 0 ? "wygląd" : null,
        (roi.center_line_filter?.bands ?? []).some((b) => b.enabled !== false) ? "położenie" : null,
      ].filter((name) => name !== null);
      return names.length > 0 ? `Filtr: ${names.join(", ")}` : null;
    }
    case "dialogue": {
      const names = [
        speakerRuleCount(editor) > 0 ? "bez imion" : null,
        roi.multi_line ? "osobne kwestie" : null,
      ].filter((name) => name !== null);
      return names.length > 0 ? names.join(", ").replace(/^./, (c) => c.toUpperCase()) : null;
    }
  }
}
