import { countLabel } from "#lib/utils/format.ts";
import type { PackWizardState, StepId } from "./wizard-state.svelte";

export type StageState = "done" | "active" | "ready" | "blocked" | "attention";

export type StageSignal = {
  state: StageState;
  /** One-line reason shown in the rail and the readiness strip. */
  detail: string;
};

/** Stage order, shared by the rail and the progress ring. */
export const STAGE_ORDER: StepId[] = [
  "workspace",
  "preset",
  "subtitles",
  "audio",
  "manifest",
  "cover",
  "settings",
  "validation",
  "build",
];

/**
 * What the author still has to do before this stage is *finished*, in one
 * line. Empty string means nothing is outstanding. This is the honest
 * "production complete" view: a stage is done when its artefacts exist, not
 * when the author clicked past it.
 */
export function stageOutstanding(wizard: PackWizardState, step: StepId): string {
  switch (step) {
    case "workspace":
      return wizard.folderPath ? "" : "Wybierz folder projektu";
    case "preset":
      return wizard.presetResolved
        ? ""
        : "Zapisz preset.json w edytorze albo pomiń go dla voicepacka tylko HOOK";
    case "subtitles": {
      if (wizard.subtitles.length === 0) return "Wczytaj napisy";
      const empty = wizard.subtitles.length - subtitlesWithText(wizard);
      return empty > 0
        ? `Uzupełnij lub usuń ${countLabel(
            empty,
            "wpis bez tekstu",
            "wpisy bez tekstu",
            "wpisów bez tekstu",
          )}`
        : "";
    }
    case "audio": {
      if (wizard.clipsReadFailed) return "Nie udało się odczytać klipów";
      if (wizard.subtitles.length === 0) return "Najpierw wczytaj napisy";
      const missing = missingClipCount(wizard);
      return missing > 0
        ? `Uzupełnij ${countLabel(missing, "brakujący klip", "brakujące klipy", "brakujących klipów")}`
        : "";
    }
    case "manifest": {
      const errors = wizard.validateManifest();
      return errors.length > 0 ? errors[0]!.message : "";
    }
    case "cover":
      return wizard.folderSummary?.cover ? "" : "Opcjonalna — możesz pominąć";
    case "settings":
      return "Opcjonalne — voicepack użyje ustawień aplikacji";
    case "validation": {
      const report = wizard.validationReport;
      if (!report) return "Uruchom walidację";
      if (report.errors.length > 0) {
        return `${countLabel(report.errors.length, "błąd do poprawy", "błędy do poprawy", "błędów do poprawy")}`;
      }
      if (report.warnings.length > 0 && !wizard.warningsAcknowledged) {
        return "Potwierdź ostrzeżenia";
      }
      return "";
    }
    case "build":
      return wizard.buildResult ? "" : "Zbuduj archiwum ZIP";
  }
}

/**
 * What the readiness strip says once a stage has nothing outstanding. The
 * strip is part of the frame, not a transient alert: without a settled line
 * it would disappear the moment a stage completes, moving the commit bar up
 * under the author's cursor and leaving "done" as the only unlabelled state
 * on the bench.
 */
export function stageSettled(wizard: PackWizardState, step: StepId): string {
  switch (step) {
    case "workspace":
      return "Folder projektu wskazany — możesz wczytać napisy.";
    case "preset":
      if (wizard.pendingPreset && !wizard.presetSkipped) {
        return "Zmiany w presecie zapiszą się przy przejściu do innego etapu.";
      }
      return wizard.folderSummary?.has_preset
        ? "Preset zapisany — OCR może z niego korzystać."
        : "Preset pominięty — voicepack tylko HOOK, bez OCR.";
    case "subtitles":
      return `Napisy gotowe — ${countLabel(
        wizard.subtitles.length,
        "wpis ma tekst",
        "wpisy mają tekst",
        "wpisów ma tekst",
      )}.`;
    case "audio":
      return "Każdy napis ma nagranie — audio jest kompletne.";
    case "manifest":
      return "Manifest kompletny — wszystkie wymagane pola są wypełnione.";
    case "cover":
      return "Okładka obecna w folderze — możesz ją podmienić lub zostawić.";
    case "settings":
      return "Ustawienia voicepacka zapisane — nadpiszą ustawienia aplikacji.";
    case "validation":
      return "Walidacja czysta — voicepack jest gotowy do budowy.";
    case "build":
      return "Archiwum zapisane — gotowe do publikacji w repozytorium.";
  }
}

/** Cover and pack settings are genuinely optional, so they never block. */
export function stageIsOptional(step: StepId): boolean {
  return step === "cover" || step === "settings";
}

/** `true` when a stage is mid-flight, so readiness messaging can say so. */
export function stageIsBusy(wizard: PackWizardState, step: StepId): boolean {
  switch (step) {
    case "subtitles":
      return wizard.subtitlesSaving;
    case "manifest":
      return wizard.manifestSaving;
    case "settings":
      return wizard.settingsSaving;
    case "cover":
      return wizard.coverLoading;
    case "build":
      return wizard.building;
    default:
      return false;
  }
}

/** `true` when the stage's artefacts are complete. */
export function stageIsComplete(wizard: PackWizardState, step: StepId): boolean {
  if (stageIsOptional(step)) return true;
  return stageOutstanding(wizard, step) === "";
}

/**
 * `true` when moving forward from this stage is allowed. Mirrors the wizard's
 * original navigation contract: only in-flight writes and a failed validation
 * block, so an author can always jump ahead to fill in metadata and come back.
 */
export function stageCanAdvance(wizard: PackWizardState, step: StepId): boolean {
  switch (step) {
    case "workspace":
      return wizard.folderPath !== null;
    case "preset":
      return wizard.presetResolved;
    case "subtitles":
      return !wizard.subtitlesSaving;
    case "audio":
      return !wizard.busy;
    case "manifest":
      return !wizard.manifestSaving && wizard.validateManifest().length === 0;
    case "cover":
      return !wizard.coverLoading;
    case "settings":
      return !wizard.settingsSaving;
    case "validation": {
      const report = wizard.validationReport;
      return (
        report !== null &&
        report.errors.length === 0 &&
        !wizard.validating &&
        (report.warnings.length === 0 || wizard.warningsAcknowledged)
      );
    }
    case "build":
      return false;
  }
}

/** `true` when the stage's outstanding work is a failure rather than unfinished work. */
export function stageNeedsAttention(wizard: PackWizardState, step: StepId): boolean {
  if (step === "validation") return (wizard.validationReport?.errors.length ?? 0) > 0;
  if (step === "audio") return wizard.clipsReadFailed;
  return false;
}

/** What the author should read when a stage cannot be left right now. */
export function stageBlockReason(wizard: PackWizardState, step: StepId): string | null {
  if (stageCanAdvance(wizard, step)) return null;
  if (step === "validation" && wizard.validating) return "Walidacja w toku…";
  if (step === "audio" && wizard.busy) {
    return wizard.transcoding ? "Import audio w toku…" : "Skanowanie w toku…";
  }
  if (step === "build" && wizard.building) return "Budowanie archiwum ZIP…";
  if (stageIsBusy(wizard, step)) return "Zapisywanie zmian…";
  return null;
}

/** `true` when an optional stage has actually produced its artefact. Optional
 * stages have no outstanding work by definition, so without this a skipped
 * cover and a shipped one would look identical in the rail. */
export function optionalStageHasArtefact(wizard: PackWizardState, step: StepId): boolean {
  if (step === "cover") return Boolean(wizard.folderSummary?.cover);
  if (step === "settings") return wizard.folderSummary?.has_settings === true;
  return false;
}

/** Rail state for a stage. */
export function stageSignal(
  wizard: PackWizardState,
  step: StepId,
  index: number,
  current: number,
): StageSignal {
  const detail = stageOutstanding(wizard, step);
  if (index === current) {
    // An in-flight write or scan is the real reason the stage cannot be left,
    // so it outranks the missing-content message.
    const busy = stageIsBusy(wizard, step);
    return { state: "active", detail: busy ? (stageBlockReason(wizard, step) ?? detail) : detail };
  }
  if (index > wizard.furthestStep) {
    return { state: "ready", detail: "Ukończ poprzednie etapy" };
  }
  // A stage ahead of the author's position never claims a tick, however
  // finished the folder already is: stepping back rewinds the pipeline, so the
  // stages after the one being edited stop looking done.
  if (index > current) {
    if (stageNeedsAttention(wizard, step)) return { state: "attention", detail };
    return stageIsComplete(wizard, step)
      ? { state: "ready", detail }
      : { state: "blocked", detail };
  }
  if (stageIsOptional(step)) {
    // An optional stage is only "done" once its artefact exists: nothing was
    // produced by skipping it, and a tick would put it on par with work the
    // author actually shipped.
    return optionalStageHasArtefact(wizard, step)
      ? { state: "done", detail: "" }
      : { state: "ready", detail };
  }
  if (stageIsComplete(wizard, step)) return { state: "done", detail: "" };
  if (stageNeedsAttention(wizard, step)) return { state: "attention", detail };
  return { state: "blocked", detail };
}

/** How many reached stages hold complete artefacts, plus the derived ratio. */
export function stageProgress(wizard: PackWizardState): {
  done: number;
  total: number;
  ratio: number;
} {
  const reached = STAGE_ORDER.slice(0, wizard.furthestStep + 1);
  const done = reached.filter(
    (step) => !stageIsOptional(step) && stageIsComplete(wizard, step),
  ).length;
  const total = STAGE_ORDER.filter((step) => !stageIsOptional(step)).length;
  return { done, total, ratio: done / total };
}

export type ChecklistItem = {
  key: "subtitles" | "audio" | "manifest" | "matching" | "cover" | "settings";
  label: string;
  ok: boolean;
  note: string;
};

/**
 * The six artefacts a pack needs, shared by the Folder stage (first look at a
 * project) and the Validation stage (final look before build) so both name
 * the same six things the same way.
 */
export function packChecklist(wizard: PackWizardState): ChecklistItem[] {
  const summary = wizard.folderSummary;
  const coverage = clipCoverage(wizard);
  return [
    {
      key: "subtitles",
      label: "Napisy",
      ok: wizard.subtitles.length > 0,
      note:
        wizard.subtitles.length > 0
          ? countLabel(wizard.subtitles.length, "wpis", "wpisy", "wpisów")
          : "brak wpisów",
    },
    {
      key: "audio",
      label: "Audio",
      ok: wizard.clipIds.size > 0 && !wizard.clipsReadFailed,
      // A partial pack states its coverage rather than just "nagrane": the
      // count alone reads as complete next to a much larger subtitle count.
      note: wizard.clipsReadFailed
        ? "nie udało się odczytać"
        : wizard.clipIds.size === 0
          ? "brak plików"
          : coverage !== null && coverage < 1
            ? `${countLabel(wizard.clipIds.size, "klip", "klipy", "klipów")} · ${Math.round(coverage * 100)}%`
            : countLabel(wizard.clipIds.size, "klip", "klipy", "klipów"),
    },
    {
      key: "manifest",
      label: "Manifest",
      ok: !!summary?.manifest,
      note: summary?.manifest ? "kompletny" : "do uzupełnienia",
    },
    {
      key: "matching",
      label: "Źródło dopasowania",
      ok: !!(summary?.has_preset || summary?.has_plugin),
      note:
        summary?.has_preset && summary?.has_plugin
          ? "preset + wtyczka"
          : summary?.has_preset
            ? "preset OCR"
            : summary?.has_plugin
              ? "wtyczka HOOK"
              : "brak (preset.json lub plugin.dll)",
    },
    {
      key: "cover",
      label: "Okładka",
      ok: !!summary?.cover,
      note: summary?.cover ? "obecna" : "brak (opcjonalna)",
    },
    {
      key: "settings",
      label: "Ustawienia voicepacka",
      ok: !!summary?.has_settings,
      note: summary?.has_settings ? "obecne" : "brak (opcjonalne)",
    },
  ];
}

/** Subtitles whose current text is non-empty. Memoized on the wizard so this
 * and every other reader (checklist, step-audio's match count) share one
 * scan per `subtitles` change instead of each re-deriving it. */
export function subtitlesWithText(wizard: PackWizardState): number {
  return wizard.subtitlesWithTextCount;
}

/** Subtitles with no matching clip in the pack. Memoized on the wizard —
 * see {@link subtitlesWithText}. */
export function missingClipCount(wizard: PackWizardState): number {
  return wizard.missingClipCount;
}

/** Share of subtitles that have a matching clip, 0–1. `null` when the clip
 * list could not be read — a failed read must not be presented as 0 %. */
export function clipCoverage(wizard: PackWizardState): number | null {
  if (wizard.clipsReadFailed) return null;
  if (wizard.subtitles.length === 0) return 0;
  return (wizard.subtitles.length - missingClipCount(wizard)) / wizard.subtitles.length;
}
