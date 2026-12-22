import { beforeEach, afterEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { open, save } from "@tauri-apps/plugin-dialog";
import Manifest from "#lib/components/pack-builder/step-manifest.svelte";
import Settings from "#lib/components/pack-builder/step-settings.svelte";
import Folder from "#lib/components/pack-builder/step-folder.svelte";
import Build from "#lib/components/pack-builder/step-build.svelte";
import Validation from "#lib/components/pack-builder/step-validation.svelte";
import Subtitles from "#lib/components/pack-builder/step-subtitles.svelte";
import { PackWizardState } from "#lib/components/pack-builder/wizard-state.svelte.ts";
import { commands } from "#lib/bindings.ts";
vi.mock("@tauri-apps/plugin-dialog");
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => vi.unstubAllGlobals());

test("workspace stage is a folder picker and nothing else", async () => {
  const wizard = new PackWizardState();
  const view = render(Folder, { wizard });
  // Empty state: the prompt plus the one field/button pair, no second option.
  expect(view.getByText("Wskaż folder projektu")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Utwórz nowy projekt" })).toBeNull();
  expect(view.queryByText("Stan zawartości")).toBeNull();

  // Picking only pastes the path into the field: the card keeps its shape, so
  // the prompt is still there and no second surface describes the folder.
  wizard.folderPath = "C:/packs/test";
  await tick();
  expect(view.getByLabelText("Ścieżka folderu projektu")).toHaveValue("C:/packs/test");
  expect(view.getByText("Wskaż folder projektu")).toBeInTheDocument();
  expect(view.queryByText("Folder projektu")).toBeNull();
  expect(view.getByRole("button", { name: "Wybierz folder" })).toBeInTheDocument();
});

test("manifest fields and requirement validation update the draft without writing files", async () => {
  const wizard = new PackWizardState();
  const view = render(Manifest, { wizard });
  const fields = [
    ["Nazwa", "name", "Game"],
    ["Wersja", "version", "2.0.0"],
    ["Autor", "author", "Me"],
    ["Silnik TTS", "tts_engine", "Engine"],
    ["Głos", "tts_voice", "Voice"],
    [/Język/, "locale", "pl"],
    ["Opis", "description", "Description"],
  ] as const;
  for (const [label, key, value] of fields) {
    await fireEvent.input(view.getByLabelText(label), { target: { value } });
    expect(wizard.manifestForm[key]).toBe(value);
  }
  await fireEvent.click(view.getByRole("button", { name: "Dodaj" }));
  expect(view.getByText("Nazwa jest wymagana")).toBeInTheDocument();
  await fireEvent.input(view.getByPlaceholderText("np. Spolszczenie RDR2"), {
    target: { value: "Mod" },
  });
  expect(view.getByText("Opis jest wymagany")).toBeInTheDocument();
  await fireEvent.input(view.getByPlaceholderText("Jak zainstalować to wymaganie"), {
    target: { value: "Install" },
  });
  await fireEvent.input(view.getByPlaceholderText("https://…"), {
    target: { value: "http://bad" },
  });
  expect(view.getByText("URL musi zaczynać się od https://")).toBeInTheDocument();
  await fireEvent.input(view.getByPlaceholderText("https://…"), {
    target: { value: "https://example.com" },
  });
  expect(wizard.manifestForm.requirements).toEqual([
    { name: "Mod", description: "Install", url: "https://example.com" },
  ]);
  await fireEvent.click(view.getByRole("button", { name: "Usuń wymaganie" }));
  expect(wizard.manifestForm.requirements).toEqual([]);
});

test("optional pack settings initialize defaults, edit values, and preserve them across toggles", async () => {
  const wizard = new PackWizardState();
  const view = render(Settings, { wizard });
  for (const name of ["Włącz nadpisania dźwięku", "Włącz nadpisania OCR", "Włącz nadpisania HOOK"])
    await fireEvent.click(view.getByRole("switch", { name }));
  const sliders = view.getAllByRole("slider");
  // Sound: 2. OCR: capture, backoff ticks, backoff ceiling + quality/hold 5. Hook: 0.
  expect(sliders).toHaveLength(10);
  for (const slider of sliders) await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(wizard.settingsForm.sound).toEqual({ playback_speed: 1.05, max_catch_up_speed: 1.25 });
  expect(wizard.settingsForm.ocr).toMatchObject({
    capture_interval: 260,
    backoff_after_quiet_ticks: 13,
    backoff_max_interval_ms: 550,
  });
  await fireEvent.click(view.getByRole("radio", { name: "Maszynowo" }));
  await fireEvent.click(view.getByRole("radio", { name: "Cały tekst (fuzzy)" }));
  expect(wizard.settingsForm.ocr.match_strategy).toBe("typewriter");
  expect(wizard.settingsForm.hook.match_strategy).toBe("wholetext");
  await fireEvent.click(view.getAllByRole("switch").find((el) => !el.hasAttribute("aria-label"))!);
  // Adaptive off hides the two backoff sliders: sound 2 + capture 1 + quality/hold 5.
  expect(view.getAllByRole("slider")).toHaveLength(8);
  const sound = view.getByRole("switch", { name: "Włącz nadpisania dźwięku" });
  await fireEvent.click(sound);
  await fireEvent.click(sound);
  expect(wizard.settingsForm.sound.playback_speed).toBe(1.05);
});

test("a pack's own confidence threshold shows and saves unchanged until the author moves a field", async () => {
  const wizard = new PackWizardState();
  vi.spyOn(commands, "readPackSettings").mockResolvedValue({ ocr: { confidence_threshold: 0.6 } });
  const write = vi.spyOn(commands, "writePackSettings").mockResolvedValue(null);
  wizard.folderPath = "pack";
  await wizard.loadSettings();
  const view = render(Settings, { wizard });

  const confidence = view.getByText("Próg pewności").closest(".studio-setting-row") as HTMLElement;
  expect(confidence.querySelector(".studio-setting-value")?.textContent?.trim()).toBe("0.60");

  const minText = view.getByText("Minimalna długość tekstu").closest(".studio-setting-row");
  await fireEvent.keyDown(minText!.querySelector('[role="slider"]')!, { key: "ArrowRight" });
  expect(wizard.settingsForm.ocr).toEqual({ confidence_threshold: 0.6, min_text_length: 3 });
  expect(await wizard.saveSettings()).toBe(true);
  expect(write.mock.calls[0]?.[1]).toEqual({
    ocr: { confidence_threshold: 0.6, min_text_length: 3 },
  });
  vi.restoreAllMocks();
});

test("hiding the hold-skip switch removes the forced re-detection budget", async () => {
  const wizard = new PackWizardState();
  const view = render(Settings, { wizard });
  await fireEvent.click(view.getByRole("switch", { name: "Włącz nadpisania OCR" }));
  expect(view.getByText("Wymuszona ponowna detekcja")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("switch", { name: "Pomijaj detekcję przy stałym napisie" }));
  expect(wizard.settingsForm.ocr.hold_skip_detection).toBe(false);
  expect(view.queryByText("Wymuszona ponowna detekcja")).toBeNull();
});

test("the quiet-tick budget reads as the wall-clock silence it buys", async () => {
  const wizard = new PackWizardState();
  const view = render(Settings, { wizard });
  await fireEvent.click(view.getByRole("switch", { name: "Włącz nadpisania OCR" }));
  // Defaults: the bare tick count 12 × 250 ms capture interval = 3.0 s of quiet.
  expect(view.getByText("12", { selector: ".studio-setting-value" })).toBeInTheDocument();
  expect(view.getByText("(3.0 s)")).toBeInTheDocument();
  // The interval is editable, so the derived seconds follow it.
  const [captureInterval, backoffTicks] = view.getAllByRole("slider");
  await fireEvent.keyDown(captureInterval, { key: "ArrowRight" });
  await tick();
  expect(view.getByText("(3.1 s)")).toBeInTheDocument();
  await fireEvent.keyDown(backoffTicks, { key: "ArrowRight" });
  await tick();
  expect(view.getByText("13", { selector: ".studio-setting-value" })).toBeInTheDocument();
});

test("workspace selection handles cancellation, errors and a pasted path", async () => {
  const wizard = new PackWizardState();
  const setFolder = vi.spyOn(wizard, "setFolder").mockResolvedValue();
  const view = render(Folder, { wizard });
  vi.mocked(open)
    .mockResolvedValueOnce(null)
    .mockRejectedValueOnce("Dialog failed")
    .mockResolvedValue("C:/packs");
  const choose = view.getByRole("button", { name: "Wybierz folder" });
  await fireEvent.click(choose);
  expect(setFolder).not.toHaveBeenCalled();
  await fireEvent.click(choose);
  expect(await view.findByRole("alert")).toHaveTextContent("Dialog failed");
  await fireEvent.click(choose);
  await waitFor(() => expect(setFolder).toHaveBeenCalledWith("C:/packs"));
  // The path field is the stage's other entry point — pasting a path is the
  // same act as picking a folder, not a separate "create project" flow.
  await fireEvent.input(view.getByLabelText("Ścieżka folderu projektu"), {
    target: { value: " C:/typed/pack " },
  });
  await fireEvent.keyDown(view.getByLabelText("Ścieżka folderu projektu"), { key: "Enter" });
  await waitFor(() => expect(setFolder).toHaveBeenCalledWith("C:/typed/pack"));
});

test("build destination uses a safe name and presents progress, checksum and distribution actions", async () => {
  const wizard = new PackWizardState();
  wizard.manifestForm.name = "Tést Game!";
  const onOpenDistribution = vi.fn();
  const view = render(Build, { wizard, onOpenDistribution });
  vi.mocked(save).mockResolvedValue("C:/game.zip");
  await fireEvent.click(view.getByRole("button", { name: "Wybierz lokalizację" }));
  await waitFor(() => expect(wizard.outPath).toBe("C:/game.zip"));
  expect(save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "test-game.zip" }));
  wizard.building = true;
  wizard.buildProgress = { done: 1024, total: 2048, filesDone: 1, filesTotal: 2 };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
  expect(view.getByRole("button", { name: "Zmień" })).toBeDisabled();
  wizard.building = false;
  wizard.buildResult = { outPath: "C:/game.zip", fileSizeBytes: 2048, checksum: "abc123" };
  await tick();
  expect(view.getByRole("status")).toHaveTextContent("abc123");
  // The archive states its own weight next to its filename.
  expect(view.getByText(/2\.00 KB/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Pokaż wpis index.json" }));
  expect(onOpenDistribution).toHaveBeenCalledOnce();
  await fireEvent.click(view.getByRole("button", { name: "Zacznij od nowa" }));
  // Resetting discards the manifest form and the build result, so the flow
  // now asks for confirmation first.
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść projekt" }));
  expect(wizard.buildResult).toBeNull();
  vi.mocked(save).mockRejectedValue("Read only");
  await fireEvent.click(view.getByRole("button", { name: "Wybierz lokalizację" }));
  expect(await view.findByRole("alert")).toHaveTextContent("Read only");
});

test("validation distinguishes blocking errors, warnings, skipped files and progress", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  const run = vi.spyOn(wizard, "runValidation").mockResolvedValue();
  const view = render(Validation, { wizard });
  wizard.validationError = "Read failed";
  await tick();
  expect(view.getByRole("alert")).toHaveTextContent("Read failed");
  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  expect(run).toHaveBeenCalledOnce();
  wizard.validating = true;
  wizard.validationProgress = { done: 1, total: 4 };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "25");
  wizard.validating = false;
  wizard.validationReport = {
    errors: [{ path: "audio/a.ogg", message: "Corrupt audio" }],
    warnings: [
      { path: "preset.json", message: "Missing ROI" },
      { path: null, message: "Ignored notes" },
    ],
    manifest: null,
    subtitle_count: 2,
    clip_count: 1,
    cover: null,
    has_preset: true,
    has_plugin: false,
    has_settings: false,
    extra_image_count: 0,
  };
  await tick();
  for (const text of ["Corrupt audio", "Missing ROI", "Ignored notes"])
    expect(view.getByText(text)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("switch"));
  expect(wizard.warningsAcknowledged).toBe(true);
  wizard.validationReport.errors = [];
  wizard.validationReport.warnings = [];
  await tick();
  expect(view.getByText("Walidacja czysta — gotowe do budowy")).toBeInTheDocument();
});

test("subtitle editor imports JSON, edits and removes rows, and saves explicit changes", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  const write = vi.spyOn(commands, "writePackSubtitles").mockResolvedValue(null);
  const view = render(Subtitles, { wizard });
  expect(view.getByRole("button", { name: "Zapisz napisy" })).toBeDisabled();
  await fireEvent.click(view.getByRole("radio", { name: "JSON" }));
  await fireEvent.input(view.getByRole("textbox"), {
    target: { value: JSON.stringify({ entries: [{ id: "one", text: "Hello" }] }) },
  });
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj JSON" }));
  expect(wizard.subtitles).toEqual([{ id: "one", text: "Hello" }]);
  await fireEvent.input(view.getByPlaceholderText("Tekst napisu…"), {
    target: { value: "Edited" },
  });
  expect(wizard.subtitles[0].text).toBe("Edited");
  await fireEvent.click(view.getByRole("button", { name: "Zapisz napisy" }));
  await waitFor(() =>
    expect(write).toHaveBeenCalledWith("C:/pack", [{ id: "one", text: "Edited" }]),
  );
  await fireEvent.click(view.getByRole("button", { name: "Usuń wiersz" }));
  expect(wizard.subtitles).toEqual([]);
  await fireEvent.click(view.getByRole("button", { name: "Dodaj wiersz" }));
  expect(wizard.subtitles).toHaveLength(1);
});

test("importing over unsaved subtitle edits asks first and can be declined", async () => {
  const wizard = new PackWizardState();
  wizard.folderPath = "C:/pack";
  wizard.subtitles = [{ id: "one", text: "Kept" }];
  const view = render(Subtitles, { wizard });
  await fireEvent.click(view.getByRole("radio", { name: "JSON" }));
  await fireEvent.input(view.getByLabelText("Dokument JSON z napisami"), {
    target: { value: JSON.stringify({ entries: [{ id: "two", text: "Loaded" }] }) },
  });
  // A clean list replaces without ceremony.
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj JSON" }));
  await waitFor(() => expect(wizard.subtitles).toEqual([{ id: "two", text: "Loaded" }]));

  // Now the list holds unsaved edits, so the same action must ask first.
  await fireEvent.input(view.getByPlaceholderText("Tekst napisu…"), {
    target: { value: "Edited but unsaved" },
  });
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj JSON" }));
  const dialog = await view.findByRole("dialog");
  expect(dialog).toBeInTheDocument();
  // Declining keeps the edited rows exactly as they were.
  await fireEvent.click(view.getByRole("button", { name: "Zachowaj i wróć" }));
  await waitFor(() => expect(view.queryByRole("dialog")).toBeNull());
  expect(wizard.subtitles).toEqual([{ id: "two", text: "Edited but unsaved" }]);

  // Confirming performs the replacement the author asked for.
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj JSON" }));
  await fireEvent.click(await view.findByRole("button", { name: "Zastąp listę" }));
  await waitFor(() => expect(wizard.subtitles).toEqual([{ id: "two", text: "Loaded" }]));
});

test("jump control scrolls the subtitle list to the requested line, clamps and rejects invalid input", async () => {
  const wizard = new PackWizardState();
  wizard.subtitles = Array.from({ length: 200 }, (_, i) => ({
    id: `subtitle_${String(i + 1).padStart(7, "0")}`,
    text: `line ${i + 1}`,
  }));
  const view = render(Subtitles, { wizard });
  const input = view.getByLabelText("Idź do linii");
  const viewport = view.container.querySelector(".overflow-y-auto") as HTMLElement;
  expect(viewport).not.toBeNull();
  const renderedIds = () =>
    [...view.container.querySelectorAll("input.font-mono")].map(
      (el) => (el as HTMLInputElement).value,
    );
  await fireEvent.input(input, { target: { value: "0" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  expect(viewport.scrollTop).toBe(0);
  await fireEvent.input(input, { target: { value: "150" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  expect(viewport.scrollTop).toBe(149 * 46);
  await fireEvent.scroll(viewport);
  expect(renderedIds()).toContain("subtitle_0000150");
  await fireEvent.input(input, { target: { value: "" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  expect(viewport.scrollTop).toBe(149 * 46);
  await fireEvent.input(input, { target: { value: "999" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  expect(viewport.scrollTop).toBe(199 * 46);
  await fireEvent.scroll(viewport);
  expect(renderedIds()).toContain("subtitle_0000200");
});

test("jump control is hidden while the subtitle list is empty", () => {
  const view = render(Subtitles, { wizard: new PackWizardState() });
  expect(view.queryByLabelText("Idź do linii")).toBeNull();
});
