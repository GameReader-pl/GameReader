import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import Page from "../../src/routes/developer/pack-builder/+page.svelte";
import { PackWizardState } from "#lib/components/pack-builder/wizard-state.svelte.ts";
import { commands, events, type PackValidationReport } from "#lib/bindings.ts";
import { open, save } from "@tauri-apps/plugin-dialog";
import { deferred } from "./deferred";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { unsavedWork } from "#lib/stores/unsaved-work.svelte.ts";
import { allSettings } from "./settings-fixture";
vi.mock("@tauri-apps/plugin-dialog");
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: vi.fn().mockResolvedValue(vi.fn()) }),
}));
const manifest = {
  id: "pack",
  name: "Pack",
  version: "1.0.0",
  author: "Me",
  tts_engine: "Engine",
  tts_voice: null,
  locale: "pl",
  description: null,
  requirements: [],
};
const report: PackValidationReport = {
  manifest,
  has_preset: true,
  has_plugin: true,
  has_settings: true,
  subtitle_count: 1,
  clip_count: 1,
  cover: null,
  extra_image_count: 0,
  errors: [],
  warnings: [],
};
let wizard: PackWizardState;
let unlisten = vi.fn<() => void>();
beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  // The "preset" stage embeds the same MinimalPresetEditor used by
  // `/developer/preset-editor` — it needs the same environment that editor's
  // own tests set up.
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([]);
  vi.spyOn(commands, "readLocalPreset").mockResolvedValue({ rois: [] });
  vi.spyOn(commands, "writeLocalPreset").mockResolvedValue(null);
  unlisten = vi.fn();
  for (const event of [
    events.packBuildProgress,
    events.packValidationProgress,
    events.packImportProgress,
    events.packScanProgress,
    events.packPreviewEnded,
  ])
    vi.spyOn(event, "listen").mockResolvedValue(unlisten);
  const attach = PackWizardState.prototype.attachListeners;
  vi.spyOn(PackWizardState.prototype, "attachListeners").mockImplementation(function (
    this: PackWizardState,
  ) {
    // Capture the real instance to exercise states controlled by asynchronous native events.
    // eslint-disable-next-line @typescript-eslint/no-this-alias
    wizard = this;
    attach.call(this);
  });
  vi.spyOn(commands, "readPackSummary").mockResolvedValue({
    manifest,
    cover: null,
    has_preset: true,
    has_plugin: true,
    has_settings: false,
  });
  vi.spyOn(commands, "readPackSubtitles").mockResolvedValue([{ id: "hello", text: "Hello" }]);
  vi.spyOn(commands, "listPackClips").mockResolvedValue(["hello"]);
  vi.spyOn(commands, "readPackSettings").mockResolvedValue(null);
  vi.spyOn(commands, "writePackManifest").mockResolvedValue(manifest);
  vi.spyOn(commands, "writePackSettings").mockResolvedValue(null);
  vi.spyOn(commands, "validatePackDir").mockResolvedValue(report);
  vi.mocked(open).mockResolvedValue("C:/pack");
});
afterEach(() => vi.unstubAllGlobals());

test("pack authoring advances through every step, gates warnings and builds before exposing distribution", async () => {
  const build = deferred<{ checksum: string; file_size_bytes: number }>();
  vi.spyOn(commands, "buildPack").mockReturnValue(build.promise);
  vi.mocked(commands.validatePackDir).mockResolvedValue({
    ...report,
    warnings: [{ path: null, message: "Optional cover missing" }],
  });
  const view = render(Page);
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  expect(view.getByRole("button", { name: "Wstecz" })).toBeDisabled();
  await fireEvent.click(view.getByRole("button", { name: "Wybierz folder" }));
  await waitFor(() => expect(view.getByRole("button", { name: "Dalej" })).toBeEnabled());
  for (const step of ["preset", "subtitles", "audio", "manifest", "cover"]) {
    await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
    await waitFor(() => expect(wizard.step.id).toBe(step));
  }
  expect(commands.writePackManifest).toHaveBeenCalledOnce();
  await fireEvent.click(view.getByRole("button", { name: "Pomiń" }));
  await waitFor(() => expect(wizard.step.id).toBe("settings"));
  await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
  await waitFor(() => expect(wizard.validationReport).not.toBeNull());
  // The pack's matching source is reported where it belongs: the Validation
  // stage's completeness checklist, not the folder-picking stage.
  expect(view.getByText(/preset \+ wtyczka/)).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  expect(view.getByText("Potwierdź ostrzeżenia, aby kontynuować")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("switch"));
  await fireEvent.click(view.getByRole("button", { name: "Dalej" }));
  await waitFor(() => expect(wizard.step.id).toBe("build"));
  expect(view.getByRole("button", { name: "Zbuduj voicepack" })).toBeDisabled();
  // The build CTA is gated on a destination, so the stage explains that
  // instead of claiming the archive itself is the missing piece.
  expect(view.getByText("Wybierz lokalizację zapisu, aby zbudować voicepack.")).toBeInTheDocument();
  vi.mocked(save).mockResolvedValue("C:/pack.zip");
  await fireEvent.click(view.getByRole("button", { name: "Wybierz lokalizację" }));
  await fireEvent.click(view.getByRole("button", { name: "Zbuduj voicepack" }));
  expect(commands.buildPack).toHaveBeenCalledWith("C:/pack", "C:/pack.zip");
  expect(view.getByRole("button", { name: "Budowanie…" })).toBeDisabled();
  build.resolve({ checksum: "hash", file_size_bytes: 2048 });
  // The result banner carries the checksum; the destination stays in the
  // output pane above it rather than being restated here. The readiness strip
  // is a status too, so the assertion names the checksum rather than the role.
  await waitFor(() => expect(view.getByText(/blake3: hash/)).toBeInTheDocument());
  expect(view.getByText("C:/pack.zip")).toBeInTheDocument();
  expect(view.getByText("Archiwum zapisane — gotowe do publikacji w repozytorium.")).toBeVisible();
  await fireEvent.click(view.getByRole("button", { name: "Pokaż wpis index.json" }));
  expect(view.getByRole("dialog")).toBeInTheDocument();
  await fireEvent.keyDown(document, { key: "Escape" });
  await fireEvent.click(view.getByRole("button", { name: "Zacznij od nowa" }));
  // Confirmation dialog: the destructive reset needs an explicit second click.
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść projekt" }));
  expect(wizard.step.id).toBe("workspace");
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  view.unmount();
  expect(unlisten).toHaveBeenCalledTimes(5);
});

test("wizard navigation disables pending operations, invalid metadata and failed validation", async () => {
  const view = render(Page);
  await fireEvent.click(view.getByRole("button", { name: "Wybierz folder" }));
  await waitFor(() => expect(wizard.folderPath).toBe("C:/pack"));
  for (const [index, field] of [
    [2, "subtitlesSaving"],
    [3, "transcoding"],
    [4, "manifestSaving"],
    [5, "coverLoading"],
    [6, "settingsSaving"],
  ] as const) {
    wizard.stepIndex = index;
    wizard.furthestStep = index;
    wizard[field] = true;
    await tick();
    expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
    wizard[field] = false;
    await tick();
    expect(view.getByRole("button", { name: "Dalej" })).toBeEnabled();
  }
  wizard.stepIndex = 4;
  wizard.manifestForm.name = "";
  await tick();
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  wizard.manifestForm.name = "Pack";
  wizard.stepIndex = 7;
  wizard.validationReport = {
    ...report,
    errors: [{ path: "audio/hello.opus", message: "Corrupt audio" }],
  };
  await tick();
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  expect(view.getByText("Corrupt audio")).toBeInTheDocument();
  wizard.validationReport = report;
  wizard.validating = true;
  await tick();
  expect(view.getByRole("button", { name: "Dalej" })).toBeDisabled();
  wizard.validating = false;
  await tick();
  expect(view.getByRole("button", { name: "Dalej" })).toBeEnabled();
  await fireEvent.click(view.getByRole("button", { name: "Wstecz" }));
  expect(wizard.step.id).toBe("settings");
  const steps = view.getByRole("list").querySelectorAll("button");
  await fireEvent.click(steps[0]);
  await waitFor(() => expect(wizard.step.id).toBe("workspace"));
});

test("build stage names the real blocker instead of the missing archive", async () => {
  const view = render(Page);
  await fireEvent.click(view.getByRole("button", { name: "Wybierz folder" }));
  await waitFor(() => expect(wizard.folderPath).toBe("C:/pack"));
  wizard.stepIndex = 8;
  wizard.furthestStep = 8;
  await tick();
  // No validation report at all: the destination is also unset, and the
  // validation gate is the one the author has to clear first.
  expect(
    view.getByText("Uruchom etap Walidacja, aby odblokować budowę voicepacka."),
  ).toBeInTheDocument();
  expect(view.queryByText(/Do ukończenia etapu/)).toBeNull();

  wizard.folderPath = "C:/pack";
  wizard.outPath = "C:/pack.zip";
  wizard.validationReport = {
    ...report,
    errors: [{ path: "audio/a.opus", message: "Corrupt audio" }],
  };
  await tick();
  expect(
    view.getByText("Walidacja zgłasza błędy — popraw je w etapie Walidacja."),
  ).toBeInTheDocument();
  await fireEvent.keyDown(document, { key: "Escape" });

  wizard.validationReport = report;
  await tick();
  // Gate cleared and destination set: the stage no longer explains a blocker,
  // and the CTA is live again.
  expect(view.queryByText(/popraw je w etapie Walidacja/)).toBeNull();
  expect(view.queryByText(/Wybierz lokalizację zapisu/)).toBeNull();
  expect(view.getByRole("button", { name: "Zbuduj voicepack" })).toBeEnabled();

  wizard.building = true;
  await tick();
  expect(view.getByText("Budowanie archiwum ZIP…")).toBeInTheDocument();
  expect(view.queryByText(/Do ukończenia etapu/)).toBeNull();
  view.unmount();
});

test("stepping back unticks the stages the author has already passed", async () => {
  const view = render(Page);
  await fireEvent.click(view.getByRole("button", { name: "Wybierz folder" }));
  await waitFor(() => expect(wizard.folderPath).toBe("C:/pack"));
  wizard.stepIndex = 7;
  wizard.furthestStep = 7;
  wizard.subtitles = [{ id: "hello", text: "Hello" }];
  wizard.clipIds = new Set(["hello"]);
  wizard.folderSummary = {
    manifest,
    cover: null,
    has_preset: true,
    has_plugin: true,
    has_settings: false,
  };
  await tick();
  const tickedStages = () =>
    Array.from(view.getByRole("list").querySelectorAll(".studio-steps-node")).map((node) => ({
      label: node.querySelector(".studio-steps-label")?.textContent?.trim(),
      done: node.getAttribute("data-state") === "done",
    }));
  // Standing on Validation every shipped stage behind the author is ticked.
  expect(tickedStages()).toContainEqual({ label: "Manifest", done: true });
  expect(tickedStages()).toContainEqual({ label: "Walidacja", done: false });
  // Walking back to Manifest rewinds the pipeline: Validation and Build are no
  // longer behind the author, so neither may keep looking done.
  await fireEvent.click(view.getByRole("button", { name: /^Manifest/ }));
  await waitFor(() => expect(wizard.step.id).toBe("manifest"));
  expect(tickedStages()).toContainEqual({ label: "Manifest", done: false });
  expect(tickedStages()).toContainEqual({ label: "Walidacja", done: false });
  expect(tickedStages()).toContainEqual({ label: "Budowa", done: false });
  view.unmount();
});

test("unsaved subtitles and presets count as unsaved work until the generator closes", async () => {
  const view = render(Page);
  expect(unsavedWork.exists).toBe(false);
  wizard.subtitlesDirty = true;
  await tick();
  expect(unsavedWork.exists).toBe(true);
  wizard.subtitlesDirty = false;
  await tick();
  expect(unsavedWork.exists).toBe(false);
  wizard.stagePreset({ rois: [] });
  await tick();
  expect(unsavedWork.exists).toBe(true);
  view.unmount();
  expect(unsavedWork.exists).toBe(false);
});
