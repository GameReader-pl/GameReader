import { expect, test, vi } from "vitest";
import {
  PackWizardState,
  emptySettingsForm,
  isSettingsEmpty,
  toVoicePackSettings,
} from "#lib/components/pack-builder/wizard-state.svelte.ts";
import { commands, events, type PackFolderSummary, type AudioScanSummary } from "#lib/bindings.ts";

vi.mock("@tauri-apps/api/path", () => ({ join: async (...parts: string[]) => parts.join("/") }));

const manifest = {
  id: "pack",
  name: "Pack",
  version: "1.0.0",
  author: "Author",
  tts_engine: "Engine",
  tts_voice: "Voice",
  locale: "pl",
  description: "Description",
  requirements: [{ name: "Mod", description: "Install", url: "https://example.com" }],
};
const summary = () =>
  ({
    manifest,
    cover: null,
    has_settings: false,
    has_preset: true,
    has_plugin: false,
  }) as PackFolderSummary;
const scan = () =>
  ({
    scanned: 1,
    matched: 1,
    to_transcode: 1,
    already_current: 0,
    unmatched_sample: [],
    unmatched_total: 0,
    preview: [],
    problems: [],
    opus_count: 0,
    overwrite_count: 0,
    fingerprint: "scan",
    trim_silence: true,
  }) as AudioScanSummary;

function setup() {
  const wizard = new PackWizardState();
  vi.spyOn(commands, "readPackSummary").mockImplementation(async () => summary());
  vi.spyOn(commands, "listPackClips").mockResolvedValue(["first", "second"]);
  vi.spyOn(commands, "readPackSubtitles").mockResolvedValue([{ id: "first", text: "Hello" }]);
  vi.spyOn(commands, "readPackSettings").mockResolvedValue(null);
  return wizard;
}

test("a workspace that already holds clips starts with silence processing off", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  // The pack's own clips are always Opus, so the format-aware default is off.
  // Showing the box ticked over a batch that resolves to "already current" is
  // what made an explicit „Usuń ciszę” look like it did nothing.
  expect(wizard.clipIds.size).toBe(2);
  expect(wizard.trimSilence).toBe(false);
  // Without clips there is no batch to describe, so the neutral default stands.
  const empty = new PackWizardState();
  expect(empty.trimSilence).toBe(true);
});

test("ticking silence over already-imported clips plans an in-place reprocess", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  const scanAudio = vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  const transcode = vi.spyOn(commands, "transcodeAudioSources").mockResolvedValue({
    scan: { ...scan(), trim_silence: true, to_transcode: 0, overwrite_count: 0 },
    transcoded_ok: 2,
    transcoded_failed: 0,
    failures: [],
    timings: null,
    backup_dir: null,
  });

  // No source selection at all — the pack's own audio/ folder is the source.
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  expect(wizard.reprocessingPack).toBe(true);
  expect(scanAudio).toHaveBeenCalledOnce();
  expect(scanAudio.mock.calls[0][1]).toEqual(["C:/pack/audio"]);
  expect(wizard.pendingImportCount).toBe(2);

  // Leaving the stage forward must actually run the reviewed plan instead of
  // discarding it — the reported "nothing happens, it just goes to Manifest".
  wizard.furthestStep = 3;
  wizard.stepIndex = 3;
  await wizard.goTo("manifest");
  expect(transcode).toHaveBeenCalledOnce();
  expect(wizard.step.id).toBe("manifest");
});

test("a failed in-place import keeps the author on Audio with the plan restored", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  vi.spyOn(commands, "transcodeAudioSources").mockRejectedValue(
    "Pliki lub napisy zmieniły się od podglądu.",
  );
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  wizard.furthestStep = 3;
  wizard.stepIndex = 3;

  await wizard.goTo("manifest");
  expect(wizard.step.id).toBe("audio");
  expect(wizard.audioError).toContain("zmieniły się od podglądu");
  // The selection survives so a rescan is one click rather than a re-pick.
  expect(wizard.pendingPaths).toEqual(["C:/pack/audio"]);
  expect(wizard.reprocessingPack).toBe(true);
});

test("unticking silence abandons an in-place plan without touching clips", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  expect(wizard.scanSummary).not.toBeNull();

  await wizard.updateAudioOptions({ mapping: "id", trim_silence: false }, "C:/pack/audio");
  expect(wizard.scanSummary).toBeNull();
  expect(wizard.pendingPaths).toEqual([]);
  expect(wizard.reprocessingPack).toBe(false);
  expect(wizard.clipIds.size).toBe(2);
});

test("an in-place reprocess pins ID mapping and ignores mapping clicks", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  const scanAudio = vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  expect(scanAudio).toHaveBeenCalledOnce();

  // Order pairing is impossible against the pack's own folder, so the click is
  // absorbed: the reviewed plan and the options it will import with must stay
  // identical or the fingerprint check rejects the import.
  await wizard.updateAudioOptions({ mapping: "order", trim_silence: true }, "C:/pack/audio");
  expect(wizard.audioOptions.mapping).toBe("id");
  expect(scanAudio).toHaveBeenCalledOnce();
});

test("picking sources clears the in-place reprocess intent and the manual tick", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  expect(wizard.reprocessingPack).toBe(true);

  // The component's `pick()` drops the plan before scanning a new selection.
  wizard.clearSources();
  wizard.audioOptions = { ...wizard.audioOptions, trim_silence: null };
  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 0,
    to_transcode: 3,
    trim_silence: true,
  });
  await wizard.scanSources(["C:/other"]);

  // A fresh selection must not be labelled as an in-place reprocess (that
  // mislabel pins mapping to `id` and makes unticking discard the selection).
  expect(wizard.reprocessingPack).toBe(false);
  expect(wizard.pendingPaths).toEqual(["C:/other"]);
  expect(wizard.audioOptions.trim_silence).toBeNull();
  // Non-Opus sources resolve the automatic default back to on.
  expect(wizard.trimSilence).toBe(true);
});

test("a batch where every file failed keeps the author on Audio", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  wizard.subtitles = [{ id: "one", text: "First" }];
  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 0,
    to_transcode: 1,
    trim_silence: true,
  });
  vi.spyOn(commands, "transcodeAudioSources").mockResolvedValue({
    scan: { ...scan(), to_transcode: 1, trim_silence: true },
    transcoded_ok: 0,
    transcoded_failed: 1,
    failures: [{ id: "one", ok: false, error: "corrupt source" }],
    timings: null,
    backup_dir: null,
  });
  await wizard.scanSources(["C:/sources"]);
  wizard.furthestStep = 3;
  wizard.stepIndex = 3;

  await wizard.goTo("manifest");
  // Per-item failures arrive inside an `Ok` summary, so a fully failed batch
  // must be treated as a failure rather than advancing to Manifest.
  expect(wizard.step.id).toBe("audio");
  expect(wizard.audioError).toContain("Nie udało się zaimportować żadnego pliku");
});

test("switching packs resets the silence choice instead of carrying it over", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  wizard.audioOptions = { mapping: "id", trim_silence: true };
  await wizard.setFolder("C:/other");
  // A different pack is a different batch; a stale tick would show a box
  // promising work the new plan never proposes.
  expect(wizard.audioOptions.trim_silence).toBeNull();
  expect(wizard.trimSilence).toBe(false);
  expect(wizard.reprocessingPack).toBe(false);
  expect(wizard.scanSummary).toBeNull();
  expect(wizard.pendingPaths).toEqual([]);
});

test("a failed scan drops its paths so the next silence tick plans a reprocess", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  vi.spyOn(commands, "scanAudioSources").mockRejectedValue("folder unreadable");

  await wizard.scanSources(["C:/gone"]);
  expect(wizard.audioError).toBe("folder unreadable");
  // Leaving the dead paths behind would make the next tick re-run the failing
  // walk instead of planning the in-place reprocess it asked for.
  expect(wizard.pendingPaths).toEqual([]);
  expect(wizard.reprocessingPack).toBe(false);

  vi.spyOn(commands, "scanAudioSources").mockResolvedValue({
    ...scan(),
    opus_count: 2,
    to_transcode: 2,
    overwrite_count: 2,
    trim_silence: true,
  });
  await wizard.updateAudioOptions({ mapping: "id", trim_silence: true }, "C:/pack/audio");
  expect(wizard.reprocessingPack).toBe(true);
  expect(wizard.pendingImportCount).toBe(2);
});

test("opening a workspace preloads metadata, keeps edits on refresh, and resets a new pack", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  expect(wizard.folderPath).toBe("C:/pack");
  expect(wizard.manifestForm.name).toBe("Pack");
  expect(wizard.manifestForm.requirements).toEqual(manifest.requirements);
  expect(wizard.clipIds.has("first")).toBe(true);
  wizard.manifestForm.name = "Edited";
  await wizard.setFolder("C:/pack");
  expect(wizard.manifestForm.name).toBe("Edited");
  wizard.resetForNewPack();
  expect(wizard.folderPath).toBeNull();
  expect(wizard.subtitles).toEqual([]);
  expect(wizard.clipIds.size).toBe(0);
  expect(wizard.step.id).toBe("workspace");
  expect(wizard.furthestStep).toBe(0);
});

test("step progression saves edited subtitles once and blocks navigation on failure", async () => {
  const wizard = setup();
  const save = vi.spyOn(commands, "writePackSubtitles").mockResolvedValue(null);
  await wizard.setFolder("C:/pack");
  await wizard.goTo("build");
  expect(wizard.step.id).toBe("workspace");
  await wizard.back();
  await wizard.next();
  expect(wizard.step.id).toBe("preset");
  await wizard.next();
  expect(wizard.step.id).toBe("subtitles");
  const original = wizard.subtitles;
  wizard.editSubtitle(0, "text", "Changed");
  expect(original[0].text).toBe("Hello");
  wizard.editSubtitle(99, "text", "Ignored");
  await wizard.next();
  expect(wizard.step.id).toBe("audio");
  expect(save).toHaveBeenCalledExactlyOnceWith("C:/pack", [{ id: "first", text: "Changed" }]);
  await wizard.back();
  await wizard.next();
  expect(save).toHaveBeenCalledOnce();
  await wizard.back();
  wizard.addSubtitleRow();
  expect(wizard.subtitles[1].id).toBe("subtitle_0000002");
  wizard.removeSubtitleRow(0);
  expect(wizard.subtitles).toHaveLength(1);
  save.mockRejectedValue("disk full");
  await wizard.next();
  expect(wizard.step.id).toBe("subtitles");
  expect(wizard.subtitlesError).toBe("disk full");
  expect(wizard.subtitlesSaving).toBe(false);
});

test("subtitle imports retain errors and parse JSON without executing it", async () => {
  const wizard = setup();
  const fromLines = vi
    .spyOn(commands, "subtitlesFromLines")
    .mockResolvedValue([{ id: "one", text: "Line" }]);
  const fromFile = vi
    .spyOn(commands, "readSubtitlesFile")
    .mockResolvedValue([{ id: "two", text: "File" }]);
  await wizard.applyLines("Line", "pl");
  expect(fromLines).toHaveBeenCalledWith("Line", "pl");
  await wizard.applyLines("Line", " ");
  expect(fromLines).toHaveBeenLastCalledWith("Line", null);
  await wizard.applyFromFile("subtitles.json");
  expect(wizard.subtitles[0].text).toBe("File");
  wizard.applyJson('{"entries":[{"id":42,"text":"Hello"},{}]}');
  expect(wizard.subtitles).toEqual([
    { id: "42", text: "Hello" },
    { id: "", text: "" },
  ]);
  const previous = wizard.subtitles;
  wizard.applyJson("{}");
  expect(wizard.subtitles).toBe(previous);
  expect(wizard.subtitlesError).toContain("Brak listy entries");
  wizard.applyJson("invalid");
  expect(wizard.subtitlesError).toContain("JSON");
  fromLines.mockRejectedValue("lines failed");
  await wizard.applyLines("Line");
  expect(wizard.subtitlesError).toBe("lines failed");
  fromFile.mockRejectedValue("file failed");
  await wizard.applyFromFile("bad");
  expect(wizard.subtitlesError).toBe("file failed");
});

test("manifest validation blocks invalid fields and saves trimmed valid metadata", async () => {
  const wizard = setup();
  expect(wizard.validateManifest()).toHaveLength(4);
  expect(await wizard.saveManifest()).toBe(false);
  await wizard.setFolder("C:/pack");
  wizard.manifestForm.version = "latest";
  expect(
    wizard
      .validateManifest()
      .map((e) => e.message)
      .join(),
  ).toContain("semver");
  wizard.manifestForm.version = "1.0.0";
  wizard.manifestForm.locale = "";
  expect(
    wizard
      .validateManifest()
      .map((e) => e.message)
      .join(),
  ).toContain("Język");
  wizard.manifestForm.locale = "pl";
  wizard.manifestForm.requirements = [{ name: "", description: "" }];
  expect(
    wizard
      .validateManifest()
      .map((e) => e.message)
      .join(),
  ).toContain("wymaganie");
  wizard.manifestForm.requirements = [{ name: "Mod", description: "Install", url: "http://bad" }];
  expect(
    wizard
      .validateManifest()
      .map((e) => e.message)
      .join(),
  ).toContain("https://");
  wizard.manifestForm.requirements = [];
  wizard.manifestForm.name = " Trimmed ";
  wizard.manifestForm.tts_voice = "";
  wizard.manifestForm.description = "";
  const write = vi.spyOn(commands, "writePackManifest").mockResolvedValue(manifest);
  expect(await wizard.saveManifest()).toBe(true);
  expect(write).toHaveBeenCalledWith(
    "C:/pack",
    expect.objectContaining({ name: "Trimmed", tts_voice: null, description: null }),
  );
  expect(wizard.savedManifestId).toBe("pack");
  write.mockRejectedValue("disk full");
  expect(await wizard.saveManifest()).toBe(false);
  expect(wizard.manifestError).toBe("disk full");
  expect(wizard.manifestSaving).toBe(false);
});

test("optional settings only serialize enabled sections with actual values", async () => {
  const form = emptySettingsForm();
  expect(isSettingsEmpty(form)).toBe(true);
  expect(toVoicePackSettings(form)).toEqual({});
  form.soundEnabled = true;
  form.sound = { playback_speed: null };
  expect(isSettingsEmpty(form)).toBe(true);
  form.sound.playback_speed = 1.5;
  form.ocrEnabled = true;
  form.ocr = { adaptive_capture: false };
  form.hookEnabled = true;
  form.hook = { match_strategy: "exact" };
  expect(isSettingsEmpty(form)).toBe(false);
  expect(toVoicePackSettings(form)).toEqual({
    sound: { playback_speed: 1.5 },
    ocr: { adaptive_capture: false },
    hook: { match_strategy: "exact" },
  });
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  vi.mocked(commands.readPackSettings).mockResolvedValue(toVoicePackSettings(form));
  await wizard.loadSettings();
  expect(wizard.settingsForm).toEqual(form);
  const write = vi.spyOn(commands, "writePackSettings").mockResolvedValue(null);
  expect(await wizard.saveSettings()).toBe(true);
  expect(wizard.folderSummary?.has_settings).toBe(true);
  write.mockRejectedValue("invalid settings");
  expect(await wizard.saveSettings()).toBe(false);
  expect(wizard.settingsError).toBe("invalid settings");
  expect(wizard.settingsSaving).toBe(false);
});

test("validation and build failures discard prior success and allow retries", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  const validate = vi
    .spyOn(commands, "validatePackDir")
    .mockResolvedValue({ errors: [], warnings: [] } as never);
  await wizard.runValidation();
  expect(wizard.validationReport).not.toBeNull();
  validate.mockRejectedValue("validation failed");
  await wizard.runValidation();
  expect(wizard.validationReport).toBeNull();
  expect(wizard.validationError).toBe("validation failed");
  expect(wizard.validating).toBe(false);
  const build = vi
    .spyOn(commands, "buildPack")
    .mockResolvedValue({ checksum: "hash", file_size_bytes: 1024 });
  await wizard.build("pack.zip");
  expect(wizard.buildResult).toEqual({
    checksum: "hash",
    fileSizeBytes: 1024,
    outPath: "pack.zip",
  });
  expect(wizard.entryPreview("today")).toBe("");
  wizard.distributionForm = {
    download_url: "https://example.com/pack.zip",
    cover_url: "https://example.com/cover.jpg",
    min_app_version: "",
    published_at: "",
  };
  expect(wizard.distributionErrors()).toEqual([]);
  expect(JSON.parse(wizard.entryPreview("today")).voice_packs[0]).toMatchObject({
    id: "pack",
    checksum: "hash",
    has_preset: true,
  });
  build.mockRejectedValue("build failed");
  await wizard.build("pack.zip");
  expect(wizard.buildResult).toBeNull();
  expect(wizard.buildError).toBe("build failed");
  expect(wizard.building).toBe(false);
  expect(wizard.entryPreview("today")).toBe("");
});

test("audio scan, conversion, preview and deletion report results and release busy flags", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  const scanner = vi.spyOn(commands, "scanAudioSources").mockResolvedValue(scan());
  expect(await wizard.scanSources(["audio"])).toEqual(scan());
  expect(wizard.pendingPaths).toEqual(["audio"]);
  expect(wizard.busy).toBe(false);
  scanner.mockRejectedValue("scan failed");
  expect(await wizard.scanSources(["bad"])).toBeNull();
  expect(wizard.audioError).toBe("scan failed");
  const transcode = vi.spyOn(commands, "transcodeAudioSources").mockResolvedValue({
    scan: scan(),
    timings: {},
    transcoded_ok: 1,
    transcoded_failed: 0,
  } as never);
  wizard.scanSummary = scan();
  expect(await wizard.transcodeSources(["audio"])).not.toBeNull();
  expect(wizard.clipIds.size).toBe(2);
  wizard.scanSummary = scan();
  transcode.mockRejectedValue("convert failed");
  expect(await wizard.transcodeSources(["bad"])).toBeNull();
  expect(wizard.audioError).toBe("convert failed");
  expect(wizard.busy).toBe(false);
  const remove = vi.spyOn(commands, "removePackClip").mockResolvedValue(null);
  await wizard.removeClip("first");
  expect(wizard.clipIds.has("first")).toBe(false);
  remove.mockRejectedValue("remove failed");
  await wizard.removeClip("second");
  expect(wizard.audioError).toBe("remove failed");
  const preview = vi.spyOn(commands, "previewPackClip").mockResolvedValue(null);
  await wizard.previewClip("second");
  expect(preview).toHaveBeenCalledWith("C:/pack", "second");
  expect(wizard.previewingId).toBe("second");
  preview.mockRejectedValue("preview failed");
  await wizard.previewClip("second");
  expect(wizard.audioError).toBe("preview failed");
  // A failed start means nothing is playing, so the row is released rather
  // than staying on the stop button.
  expect(wizard.previewingId).toBeNull();
  vi.spyOn(commands, "stopPackPreview").mockRejectedValue("already stopped");
  await expect(wizard.stopPreview()).resolves.toBeUndefined();
  wizard.clearSources();
  expect(wizard.pendingPaths).toEqual([]);
  expect(wizard.scanSummary).toBeNull();
});

test("wizard event subscriptions update progress and detach once", async () => {
  const wizard = setup();
  const stop = vi.fn();
  for (const event of [
    events.packBuildProgress,
    events.packValidationProgress,
    events.packImportProgress,
    events.packScanProgress,
    events.packPreviewEnded,
  ])
    vi.spyOn(event, "listen").mockResolvedValue(stop);
  wizard.attachListeners();
  await Promise.resolve();
  wizard.attachListeners();
  expect(events.packBuildProgress.listen).toHaveBeenCalledOnce();
  vi.mocked(events.packBuildProgress.listen).mock.calls[0][0]({
    payload: { done: 10, total: 20, files_done: 1, files_total: 2 },
  } as never);
  expect(wizard.buildProgress).toEqual({ done: 10, total: 20, filesDone: 1, filesTotal: 2 });
  vi.mocked(events.packValidationProgress.listen).mock.calls[0][0]({
    payload: { done: 1, total: 2 },
  } as never);
  vi.mocked(events.packImportProgress.listen).mock.calls[0][0]({
    payload: { done: 3, total: 4 },
  } as never);
  vi.mocked(events.packScanProgress.listen).mock.calls[0][0]({
    payload: { scanned: 5, matched: 4 },
  } as never);
  vi.mocked(events.packPreviewEnded.listen).mock.calls[0][0]({
    payload: { id: "second" },
  } as never);
  expect(wizard.validationProgress).toEqual({ done: 1, total: 2 });
  expect(wizard.transcodeProgress).toEqual({ done: 3, total: 4 });
  expect(wizard.scanProgress).toEqual({ scanned: 5, matched: 4 });
  // The ended event only clears the row that is still marked as playing, so a
  // preview that has since moved on is not disturbed.
  expect(wizard.previewingId).toBeNull();
  wizard.previewingId = "other";
  vi.mocked(events.packPreviewEnded.listen).mock.calls[0][0]({
    payload: { id: "second" },
  } as never);
  expect(wizard.previewingId).toBe("other");
  wizard.detachListeners();
  wizard.detachListeners();
  expect(stop).toHaveBeenCalledTimes(5);
});

test("frozen distribution timestamps stay stable until unfrozen", () => {
  vi.useFakeTimers();
  const wizard = new PackWizardState();
  wizard.freezeGeneratedAt = true;
  const frozen = wizard.generatedAt();
  vi.advanceTimersByTime(1000);
  expect(wizard.generatedAt()).toBe(frozen);
  wizard.freezeGeneratedAt = false;
  expect(wizard.generatedAt()).not.toBe(frozen);
});

test("workspace readers do nothing without a folder and expose independent native read failures", async () => {
  const wizard = setup();
  await wizard.loadFolderSummary();
  await wizard.loadSubtitles();
  await wizard.loadClips();
  await wizard.loadSettings();
  expect(commands.readPackSummary).not.toHaveBeenCalled();
  expect(commands.readPackSubtitles).not.toHaveBeenCalled();
  expect(commands.listPackClips).not.toHaveBeenCalled();
  expect(commands.readPackSettings).not.toHaveBeenCalled();
  wizard.folderPath = "C:/missing";
  vi.mocked(commands.readPackSummary).mockRejectedValueOnce("Manifest unreadable");
  vi.mocked(commands.readPackSubtitles).mockRejectedValueOnce("Subtitles unreadable");
  vi.mocked(commands.listPackClips).mockRejectedValueOnce("Audio unreadable");
  vi.mocked(commands.readPackSettings).mockRejectedValueOnce("Settings unreadable");
  await wizard.loadFolderSummary();
  await wizard.loadSubtitles();
  await wizard.loadClips();
  await wizard.loadSettings();
  expect(wizard.folderSummary).toBeNull();
  expect(wizard.summaryError).toBe("Manifest unreadable");
  expect(wizard.subtitlesError).toBe("Subtitles unreadable");
  expect(wizard.audioError).toBe("Audio unreadable");
  expect(wizard.settingsError).toBe("Settings unreadable");
  await wizard.loadFolderSummary();
  await wizard.loadSubtitles();
  await wizard.loadClips();
  await wizard.loadSettings();
  expect(wizard.summaryError).toBeNull();
  expect(wizard.subtitlesError).toBeNull();
  expect(wizard.audioError).toBeNull();
  expect(wizard.settingsError).toBeNull();
  expect(wizard.manifestForm.name).toBe("Pack");
  expect(wizard.subtitles).toHaveLength(1);
  expect(wizard.clipIds.size).toBe(2);
});

test("leaving the preset stage writes its pending edits, and a failed write keeps them", async () => {
  const wizard = setup();
  await wizard.setFolder("C:/pack");
  await wizard.goTo("preset");
  const preset = { rois: [{ name: "napisy", rect: { x: 0, y: 0.5, width: 1, height: 0.5 } }] };
  const write = vi.spyOn(commands, "writeLocalPreset").mockRejectedValueOnce("disk full");
  wizard.stagePreset(preset);
  await wizard.goTo("subtitles");
  expect(wizard.step.id).toBe("preset");
  expect(wizard.presetError).toBe("disk full");
  expect(wizard.pendingPreset).toEqual(preset);

  // An invalid preset never reaches the disk, but does not trap the author.
  write.mockClear();
  write.mockResolvedValue(null);
  wizard.stagePreset({ rois: [] });
  await wizard.goTo("workspace");
  expect(wizard.step.id).toBe("workspace");
  expect(write).not.toHaveBeenCalled();

  await wizard.goTo("preset");
  wizard.stagePreset(preset);
  await wizard.goTo("subtitles");
  expect(wizard.step.id).toBe("subtitles");
  expect(write).toHaveBeenCalledWith(preset, "C:/pack/preset.json");
  expect(wizard.pendingPreset).toBeNull();

  // A pack confirmed as HOOK-only ships without the edits.
  write.mockClear();
  await wizard.goTo("preset");
  wizard.stagePreset(preset);
  wizard.presetSkipped = true;
  await wizard.goTo("subtitles");
  expect(write).not.toHaveBeenCalled();
});
