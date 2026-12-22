import { expect, test, vi } from "vitest";
import {
  PackWizardState,
  type PackWizardState as Wizard,
} from "#lib/components/pack-builder/wizard-state.svelte.ts";
import {
  clipCoverage,
  missingClipCount,
  STAGE_ORDER,
  stageNeedsAttention,
  stageCanAdvance,
  stageBlockReason,
  stageIsBusy,
  stageIsComplete,
  stageIsOptional,
  packChecklist,
  stageOutstanding,
  stageProgress,
  stageSettled,
  stageSignal,
  subtitlesWithText,
} from "#lib/components/pack-builder/stage-status.ts";
import { commands } from "#lib/bindings.ts";

function wizardWithFolder(): PackWizardState {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  return wizard;
}

test("workspace stage tracks folder presence and blocks without one", () => {
  const wizard = new PackWizardState();
  expect(stageOutstanding(wizard, "workspace")).toBe("Wybierz folder projektu");
  expect(stageIsComplete(wizard, "workspace")).toBe(false);
  expect(stageCanAdvance(wizard, "workspace")).toBe(false);
  wizard.folderPath = "C:/pack";
  expect(stageOutstanding(wizard, "workspace")).toBe("");
  expect(stageIsComplete(wizard, "workspace")).toBe(true);
});

test("subtitle stage reports missing text and blocks advance only while saving", () => {
  const wizard = wizardWithFolder();
  expect(stageOutstanding(wizard, "subtitles")).toBe("Wczytaj napisy");
  wizard.subtitles = [
    { id: "a", text: "Hello" },
    { id: "b", text: "   " },
  ];
  expect(subtitlesWithText(wizard)).toBe(1);
  expect(stageOutstanding(wizard, "subtitles")).toBe("Uzupełnij lub usuń 1 wpis bez tekstu");
  // Polish plural forms: 2-4 take „wpisy”, 5+ take „wpisów”.
  wizard.subtitles = [
    { id: "a", text: "Hello" },
    { id: "b", text: " " },
    { id: "c", text: "" },
  ];
  expect(stageOutstanding(wizard, "subtitles")).toBe("Uzupełnij lub usuń 2 wpisy bez tekstu");
  wizard.subtitles = [
    { id: "a", text: "Hello" },
    ...Array.from({ length: 5 }, (_, i) => ({ id: `e${i}`, text: "" })),
  ];
  expect(stageOutstanding(wizard, "subtitles")).toBe("Uzupełnij lub usuń 5 wpisów bez tekstu");
  wizard.subtitles = [{ id: "a", text: "Hello" }];
  expect(stageOutstanding(wizard, "subtitles")).toBe("");
  expect(stageIsComplete(wizard, "subtitles")).toBe(true);
  wizard.subtitlesSaving = true;
  expect(stageCanAdvance(wizard, "subtitles")).toBe(false);
});

test("audio stage reports missing clips and serializes on busy work", () => {
  const wizard = wizardWithFolder();
  wizard.subtitles = [
    { id: "a", text: "A" },
    { id: "b", text: "B" },
    { id: "c", text: "C" },
  ];
  expect(stageOutstanding(wizard, "audio")).toBe("Uzupełnij 3 brakujące klipy");
  wizard.clipIds = new Set(["a"]);
  expect(missingClipCount(wizard)).toBe(2);
  expect(clipCoverage(wizard)).toBeCloseTo(1 / 3);
  expect(stageOutstanding(wizard, "audio")).toBe("Uzupełnij 2 brakujące klipy");
  expect(stageCanAdvance(wizard, "audio")).toBe(true);
  wizard.scanning = true;
  expect(stageCanAdvance(wizard, "audio")).toBe(false);
  wizard.scanning = false;
  wizard.clipIds = new Set(["a", "b", "c"]);
  expect(clipCoverage(wizard)).toBe(1);
  expect(stageIsComplete(wizard, "audio")).toBe(true);
  wizard.subtitles = [];
  expect(clipCoverage(wizard)).toBe(0);
  expect(stageOutstanding(wizard, "audio")).toBe("Najpierw wczytaj napisy");
});

test("manifest stage surfaces the first validation error and blocks invalid drafts", () => {
  const wizard = wizardWithFolder();
  expect(stageOutstanding(wizard, "manifest")).toBe("Nazwa jest wymagana");
  wizard.manifestForm = {
    name: "Pack",
    version: "1.0.0",
    author: "Me",
    tts_engine: "Engine",
    tts_voice: "",
    locale: "pl-PL",
    description: "",
    requirements: [],
  };
  expect(stageOutstanding(wizard, "manifest")).toBe("");
  expect(stageCanAdvance(wizard, "manifest")).toBe(true);
  wizard.manifestForm.name = "  ";
  expect(stageCanAdvance(wizard, "manifest")).toBe(false);
});

test("the preset stage blocks forward navigation without preset.json but not with one", () => {
  const wizard = wizardWithFolder();
  expect(stageOutstanding(wizard, "preset")).toBe(
    "Zapisz preset.json w edytorze albo pomiń go dla voicepacka tylko HOOK",
  );
  expect(stageCanAdvance(wizard, "preset")).toBe(false);
  wizard.folderSummary = {
    manifest: null,
    cover: null,
    has_preset: true,
    has_plugin: false,
    has_settings: false,
  };
  expect(stageOutstanding(wizard, "preset")).toBe("");
  expect(stageCanAdvance(wizard, "preset")).toBe(true);
});

test("a confirmed HOOK-only skip lets the preset stage advance without preset.json", async () => {
  const wizard = wizardWithFolder();
  wizard.stepIndex = STAGE_ORDER.indexOf("preset");
  wizard.furthestStep = STAGE_ORDER.indexOf("preset");
  wizard.presetSkipped = true;
  expect(stageOutstanding(wizard, "preset")).toBe("");
  expect(stageCanAdvance(wizard, "preset")).toBe(true);
  expect(stageSettled(wizard, "preset")).toContain("HOOK");
  await wizard.goTo("subtitles");
  expect(wizard.step.id).toBe("subtitles");
  wizard.resetForNewPack();
  expect(wizard.presetSkipped).toBe(false);
});

test("goTo refuses to leave preset forward without a preset.json, even for a stepper jump", async () => {
  const wizard = wizardWithFolder();
  wizard.stepIndex = STAGE_ORDER.indexOf("preset");
  wizard.furthestStep = STAGE_ORDER.indexOf("preset");
  await wizard.goTo("subtitles");
  expect(wizard.step.id).toBe("preset");
  wizard.folderSummary = {
    manifest: null,
    cover: null,
    has_preset: true,
    has_plugin: false,
    has_settings: false,
  };
  await wizard.goTo("subtitles");
  expect(wizard.step.id).toBe("subtitles");
});

test("cover and settings are optional, so they never block and never hold progress back", () => {
  const wizard = wizardWithFolder();
  expect(stageIsOptional("cover")).toBe(true);
  expect(stageIsOptional("settings")).toBe(true);
  expect(stageIsComplete(wizard, "cover")).toBe(true);
  expect(stageIsComplete(wizard, "settings")).toBe(true);
  expect(stageOutstanding(wizard, "cover")).toBe("Opcjonalna — możesz pominąć");
  expect(stageOutstanding(wizard, "settings")).toBe(
    "Opcjonalne — voicepack użyje ustawień aplikacji",
  );
  expect(stageIsOptional("audio")).toBe(false);
  expect(stageIsOptional("build")).toBe(false);
});

test("validation stage describes missing, failing, unacknowledged and clean reports", () => {
  const wizard = wizardWithFolder();
  expect(stageOutstanding(wizard, "validation")).toBe("Uruchom walidację");
  expect(stageCanAdvance(wizard, "validation")).toBe(false);
  wizard.validationReport = {
    manifest: null,
    has_preset: false,
    has_plugin: false,
    has_settings: false,
    subtitle_count: 0,
    clip_count: 0,
    cover: null,
    extra_image_count: 0,
    errors: [{ path: "audio/a.opus", message: "Corrupt" }],
    warnings: [],
  };
  expect(stageOutstanding(wizard, "validation")).toBe("1 błąd do poprawy");
  wizard.validationReport.errors.push({ path: "audio/b.opus", message: "Corrupt too" });
  expect(stageOutstanding(wizard, "validation")).toBe("2 błędy do poprawy");
  wizard.validationReport.errors = [{ path: "audio/a.opus", message: "Corrupt" }];
  expect(stageCanAdvance(wizard, "validation")).toBe(false);
  wizard.validationReport.errors = [];
  wizard.validationReport.warnings = [{ path: null, message: "Skipped" }];
  expect(stageOutstanding(wizard, "validation")).toBe("Potwierdź ostrzeżenia");
  expect(stageCanAdvance(wizard, "validation")).toBe(false);
  wizard.warningsAcknowledged = true;
  expect(stageOutstanding(wizard, "validation")).toBe("");
  expect(stageCanAdvance(wizard, "validation")).toBe(true);
});

test("build stage never advances forward and is complete only with an archive", () => {
  const wizard = wizardWithFolder();
  expect(stageOutstanding(wizard, "build")).toBe("Zbuduj archiwum ZIP");
  expect(stageIsComplete(wizard, "build")).toBe(false);
  expect(stageCanAdvance(wizard, "build")).toBe(false);
  wizard.buildResult = { checksum: "hash", fileSizeBytes: 10, outPath: "pack.zip" };
  expect(stageOutstanding(wizard, "build")).toBe("");
  expect(stageIsComplete(wizard, "build")).toBe(true);
});

test("an unreadable clip list is a failure state, not outstanding work", () => {
  const wizard = wizardWithFolder();
  wizard.subtitles = [{ id: "a", text: "A" }];
  wizard.clipsReadFailed = true;
  expect(stageNeedsAttention(wizard, "audio")).toBe(true);
  expect(stageOutstanding(wizard, "audio")).toBe("Nie udało się odczytać klipów");
  wizard.clipsReadFailed = false;
  expect(stageNeedsAttention(wizard, "audio")).toBe(false);
});

test("rail signals distinguish active, locked, done and incomplete reached stages", () => {
  const wizard = wizardWithFolder();
  expect(stageSignal(wizard, "workspace", 0, 0)).toEqual({
    state: "active",
    detail: "",
  });
  expect(stageSignal(wizard, "audio", 3, 0)).toEqual({
    state: "ready",
    detail: "Ukończ poprzednie etapy",
  });
  wizard.furthestStep = 3;
  expect(stageSignal(wizard, "workspace", 0, 3)).toEqual({ state: "done", detail: "" });
  wizard.subtitles = [{ id: "a", text: "  " }];
  expect(stageSignal(wizard, "subtitles", 2, 3).state).toBe("blocked");
  expect(stageSignal(wizard, "audio", 3, 3).state).toBe("active");
  wizard.subtitles = [{ id: "a", text: "A" }];
  expect(stageSignal(wizard, "subtitles", 2, 3).state).toBe("done");
  // Optional stages never claim a tick: nothing was produced for them.
  wizard.furthestStep = 5;
  expect(stageSignal(wizard, "cover", 5, 0)).toEqual({
    state: "ready",
    detail: "Opcjonalna — możesz pominąć",
  });
  // A failed validation is a failure, not unfinished work.
  wizard.validationReport = {
    manifest: null,
    has_preset: false,
    has_plugin: false,
    has_settings: false,
    subtitle_count: 0,
    clip_count: 0,
    cover: null,
    extra_image_count: 0,
    errors: [{ path: "audio/a.opus", message: "Corrupt" }],
    warnings: [],
  };
  wizard.furthestStep = 7;
  expect(stageSignal(wizard, "validation", 7, 8).state).toBe("attention");
});

test("an optional stage only claims a tick once its artefact exists", () => {
  const wizard = wizardWithFolder();
  wizard.furthestStep = 6;
  // Nothing produced: the stage stays reachable rather than looking finished.
  expect(stageSignal(wizard, "cover", 5, 6)).toEqual({
    state: "ready",
    detail: "Opcjonalna — możesz pominąć",
  });
  // A shipped cover is real work, so it earns the same tick as a required
  // stage instead of staying indistinguishable from a skipped one.
  wizard.folderSummary = {
    manifest: null,
    cover: "images/cover.jpg",
    has_preset: false,
    has_plugin: false,
    has_settings: false,
  };
  expect(stageSignal(wizard, "cover", 5, 6)).toEqual({ state: "done", detail: "" });
  // Settings track their own artefact independently of the cover.
  wizard.stepIndex = 6;
  expect(stageSignal(wizard, "settings", 6, 6).state).toBe("active");
  wizard.folderSummary = { ...wizard.folderSummary, has_settings: true };
  wizard.furthestStep = 7;
  wizard.stepIndex = 7;
  expect(stageSignal(wizard, "settings", 6, 7)).toEqual({ state: "done", detail: "" });
});

test("stepping back unticks the stages ahead of the author", () => {
  const wizard = wizardWithFolder();
  wizard.subtitles = [{ id: "a", text: "A" }];
  wizard.clipIds = new Set(["a"]);
  wizard.folderSummary = {
    manifest: {
      id: "pack",
      name: "Pack",
      version: "1.0.0",
      author: "Me",
      tts_engine: "Engine",
      tts_voice: null,
      locale: "pl",
      description: null,
      requirements: [],
    },
    cover: "images/cover.jpg",
    has_preset: false,
    has_plugin: false,
    has_settings: true,
  };
  wizard.furthestStep = 6;
  // Standing past them, every shipped stage ticks.
  wizard.stepIndex = 7;
  expect(stageSignal(wizard, "cover", 5, 7)).toEqual({ state: "done", detail: "" });
  expect(stageSignal(wizard, "settings", 6, 7)).toEqual({ state: "done", detail: "" });
  // Going back to an earlier stage rewinds the pipeline: a stage the author
  // has not passed again must not keep claiming it is done. The cover keeps
  // its artefact, so it has nothing outstanding left to name.
  wizard.stepIndex = 4;
  expect(stageSignal(wizard, "cover", 5, 4)).toEqual({ state: "ready", detail: "" });
  expect(stageSignal(wizard, "settings", 6, 4)).toEqual({
    state: "ready",
    detail: "Opcjonalne — voicepack użyje ustawień aplikacji",
  });
  // The stage being edited is still the active one, and earlier stages keep
  // their ticks.
  expect(stageSignal(wizard, "manifest", 4, 4).state).toBe("active");
  expect(stageSignal(wizard, "audio", 3, 4).state).toBe("done");
});

test("stage progress counts reached complete stages and ignores the unvisited tail", () => {
  const wizard = wizardWithFolder();
  expect(stageProgress(wizard)).toEqual({ done: 1, total: 7, ratio: 1 / 7 });
  wizard.furthestStep = 5;
  wizard.subtitles = [{ id: "a", text: "A" }];
  wizard.clipIds = new Set(["a"]);
  wizard.manifestForm = {
    name: "Pack",
    version: "1.0.0",
    author: "Me",
    tts_engine: "Engine",
    tts_voice: "",
    locale: "pl-PL",
    description: "",
    requirements: [],
  };
  // Optional stages (cover, settings) do not count toward the total, and
  // "preset" — reached but with no preset.json — is required and incomplete,
  // so it inflates the total without inflating `done`.
  expect(stageProgress(wizard)).toEqual({ done: 4, total: 7, ratio: 4 / 7 });
});

test("pack builder coverage helpers agree with the live wizard after a folder change", async () => {
  const wizard = new PackWizardState();
  vi.spyOn(commands, "readPackSummary").mockResolvedValue({
    manifest: null,
    cover: null,
    has_preset: true,
    has_plugin: true,
    has_settings: false,
  });
  vi.spyOn(commands, "listPackClips").mockResolvedValue(["first"]);
  vi.spyOn(commands, "readPackSubtitles").mockResolvedValue([
    { id: "first", text: "Hello" },
    { id: "second", text: "Bye" },
  ]);
  await wizard.setFolder("C:/pack");
  await wizard.loadSubtitles();
  expect(clipCoverage(wizard)).toBe(0.5);
  expect(missingClipCount(wizard)).toBe(1);
  expect((wizard as Wizard).folderPath).toBe("C:/pack");
});

test("a clip read failure reports unreadable audio instead of missing clips", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  wizard.subtitles = [{ id: "a", text: "A" }];
  vi.spyOn(commands, "listPackClips").mockRejectedValue("permission denied");
  await wizard.loadClips();
  expect(wizard.clipsReadFailed).toBe(true);
  expect(wizard.audioError).toBe("permission denied");
  // A failed read must read as "unknown", not as "0 % covered".
  expect(clipCoverage(wizard)).toBeNull();
  expect(stageOutstanding(wizard, "audio")).toBe("Nie udało się odczytać klipów");
  // A later successful read restores the real numbers.
  vi.spyOn(commands, "listPackClips").mockResolvedValue(["a"]);
  await wizard.loadClips();
  expect(wizard.clipsReadFailed).toBe(false);
  expect(clipCoverage(wizard)).toBe(1);
});

test("resetting for a new pack clears the previous project's audio review state", () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/old";
  wizard.clipsReadFailed = true;
  wizard.pendingPaths = ["C:/audio"];
  wizard.scanSummary = {
    scanned: 10,
    matched: 5,
    already_current: 1,
    to_transcode: 4,
    overwrite_count: 2,
    unmatched_total: 1,
    unmatched_sample: [],
    problems: [],
    preview: [],
    trim_silence: true,
    opus_count: 0,
    fingerprint: "fp",
  };
  wizard.unmatched = [{ source: "C:/audio/x.wav", filename: "x.wav", id: "a" }];
  wizard.unmatchedTotal = 1;
  wizard.audioOptions = { mapping: "order", trim_silence: true };
  wizard.resetForNewPack();
  expect(wizard.scanSummary).toBeNull();
  expect(wizard.pendingPaths).toEqual([]);
  expect(wizard.unmatched).toEqual([]);
  expect(wizard.unmatchedTotal).toBe(0);
  expect(wizard.audioOptions.mapping).toBe("id");
  expect(wizard.audioOptions.trim_silence).toBeNull();
  expect(wizard.clipsReadFailed).toBe(false);
  expect(wizard.step.id).toBe("workspace");
});

test("an in-flight save is visible and serialized", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  wizard.subtitles = [{ id: "a", text: "A" }];
  wizard.subtitlesDirty = true;
  let release!: () => void;
  const gate = new Promise<void>((resolve) => (release = resolve));
  const write = vi.spyOn(commands, "writePackSubtitles").mockReturnValue(gate as never);
  const first = wizard.saveSubtitles();
  expect(wizard.subtitlesSaving).toBe(true);
  expect(stageIsBusy(wizard, "subtitles")).toBe(true);
  expect(stageBlockReason(wizard, "subtitles")).toBe("Zapisywanie zmian…");
  // A second save while the first is in flight must not start another write.
  await expect(wizard.saveSubtitles()).resolves.toBe(false);
  expect(write).toHaveBeenCalledOnce();
  release();
  await expect(first).resolves.toBe(true);
  expect(wizard.subtitlesSaving).toBe(false);
});

test("settings are never saved over a pack whose settings could not be read", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  vi.spyOn(commands, "readPackSettings").mockRejectedValue("read failed");
  const write = vi.spyOn(commands, "writePackSettings");
  await wizard.loadSettings();
  expect(wizard.settingsLoaded).toBe(false);
  await expect(wizard.saveSettings()).resolves.toBe(false);
  expect(write).not.toHaveBeenCalled();
  expect(wizard.settingsError).toContain("Nie wczytano ustawień");
});

test("an invalid manifest names its reason instead of leaving navigation dead", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  await expect(wizard.saveManifest()).resolves.toBe(false);
  expect(wizard.manifestError).toBe("Nazwa jest wymagana");
});

test("a failed save blocks moving forward but never traps the author", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  wizard.stepIndex = STAGE_ORDER.indexOf("settings");
  wizard.furthestStep = STAGE_ORDER.indexOf("validation");
  wizard.settingsLoaded = true;
  wizard.settingsForm.soundEnabled = true;
  vi.spyOn(commands, "writePackSettings").mockRejectedValue("disk full");
  // Forward motion is blocked by the failed write...
  await wizard.goTo("validation");
  expect(wizard.step.id).toBe("settings");
  expect(wizard.settingsError).toBe("disk full");
  // ...but going back is always allowed, so a broken write cannot trap them.
  await wizard.goTo("manifest");
  expect(wizard.step.id).toBe("manifest");
});

test("every stage names its settled state so the readiness strip never empties", () => {
  const wizard = wizardWithFolder();
  wizard.subtitles = [{ id: "a", text: "Hello" }];
  // The strip is structural: a stage with nothing outstanding still has to
  // say something, or completing a stage would collapse the strip and shift
  // the commit bar under the pointer.
  for (const step of STAGE_ORDER) {
    const settled = stageSettled(wizard, step);
    expect(settled.length).toBeGreaterThan(0);
    expect(settled).toBe(settled.trim());
  }
  expect(stageSettled(wizard, "subtitles")).toBe("Napisy gotowe — 1 wpis ma tekst.");
  expect(stageSettled(wizard, "build")).toBe(
    "Archiwum zapisane — gotowe do publikacji w repozytorium.",
  );
});

test("the artefact checklist reports measured values, not adjectives", () => {
  const wizard = wizardWithFolder();
  wizard.subtitles = [
    { id: "a", text: "A" },
    { id: "b", text: "B" },
  ];
  wizard.clipIds = new Set(["a"]);
  const byKey = Object.fromEntries(packChecklist(wizard).map((item) => [item.key, item]));
  expect(byKey.subtitles.note).toBe("2 wpisy");
  // A half-covered pack says so: the clip count alone reads as complete next
  // to a larger subtitle count.
  expect(byKey.audio.note).toBe("1 klip · 50%");
  expect(byKey.cover.note).toBe("brak (opcjonalna)");
  wizard.clipIds = new Set(["a", "b"]);
  expect(packChecklist(wizard).find((i) => i.key === "audio")?.note).toBe("2 klipy");
  wizard.clipsReadFailed = true;
  expect(packChecklist(wizard).find((i) => i.key === "audio")?.note).toBe("nie udało się odczytać");
});
