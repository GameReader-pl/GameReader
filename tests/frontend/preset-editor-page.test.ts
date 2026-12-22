import { usePlatform } from "./platform-fixture";
import { beforeEach, afterEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor, within } from "@testing-library/svelte";
import Editor from "../../src/routes/developer/preset-editor/minimal-preset-editor.svelte";
import { commands, type Preset, type Preset_Serialize } from "#lib/bindings.ts";
import { mapSpecToFramePx } from "#lib/components/preset-editor/roi-geometry.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { unsavedWork } from "#lib/stores/unsaved-work.svelte.ts";
import { allSettings } from "./settings-fixture";
import { open, save } from "@tauri-apps/plugin-dialog";
import { beforeNavigate, goto } from "$app/navigation";
vi.mock("@tauri-apps/plugin-dialog");
vi.mock("$app/navigation", () => ({ beforeNavigate: vi.fn(), goto: vi.fn() }));
beforeEach(() => {
  localStorage.clear();
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});
afterEach(() => vi.unstubAllGlobals());
type View = Pick<ReturnType<typeof within>, "getByRole">;
const SECTION_IDS: Record<string, string> = {
  Ramka: "area",
  Obraz: "image",
  Kolor: "color",
  "Zbędny tekst": "filters",
  Dialogi: "dialogue",
};
/** Points at a section (all are open side by side) and returns its column. */
const openSection = async (_view: View, label: string) => {
  const header = document.querySelector<HTMLElement>(`[data-section="${SECTION_IDS[label]}"]`);
  if (!header) throw new Error(`no section ${label}`);
  if (header.getAttribute("aria-pressed") !== "true") await fireEvent.click(header);
  // The pages bar shows one section at a time in the inspector.
  return within(
    document.querySelector<HTMLElement>(`[data-section-column="${SECTION_IDS[label]}"]`)!,
  );
};
test("preset editor saves edited regions and loads files through the native boundary", async () => {
  const write = vi.spyOn(commands, "writeLocalPreset").mockResolvedValue(null);
  vi.mocked(save).mockResolvedValue("C:/preset.json");
  const view = render(Editor);
  await openSection(view, "Ramka");
  await fireEvent.input(view.getByLabelText("Nazwa"), { target: { value: "dialogue" } });
  await fireEvent.click(view.getByRole("button", { name: "Zapisz preset" }));
  await waitFor(() => expect(write).toHaveBeenCalled());
  expect(write.mock.calls[0][0].rois[0].name).toBe("dialogue");
  expect(write.mock.calls[0][1]).toBe("C:/preset.json");
  const preset = write.mock.calls[0][0] as Preset_Serialize;
  vi.spyOn(commands, "readLocalPreset").mockResolvedValue({
    ...preset,
    rois: preset.rois.map((r) => ({ ...r, name: "Loaded" })),
  });
  vi.mocked(open).mockResolvedValue("C:/loaded.json");
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj preset" }));
  await waitFor(() => expect(view.getByLabelText("Nazwa")).toHaveValue("Loaded"));
});
test("embedded editor uses the save callback, preserves edits and reports failed saves", async () => {
  const onSave = vi.fn().mockRejectedValueOnce("Save failed").mockResolvedValue(undefined);
  const view = render(Editor, { onSave, showLoad: false });
  expect(view.queryByRole("button", { name: "Wczytaj preset" })).not.toBeInTheDocument();
  await openSection(view, "Ramka");
  await fireEvent.input(view.getByLabelText("Nazwa"), { target: { value: "Edited" } });
  await fireEvent.click(view.getByRole("button", { name: "Zapisz preset" }));
  expect(await view.findByRole("alert")).toHaveTextContent("Save failed");
  expect(view.getByLabelText("Nazwa")).toHaveValue("Edited");
  await fireEvent.click(view.getByRole("button", { name: "Zapisz preset" }));
  await waitFor(() => expect(view.queryByRole("alert")).not.toBeInTheDocument());
  expect(onSave).toHaveBeenCalledTimes(2);
});

test("embedded editor exports unsaved regions to a shareable file without saving them", async () => {
  const onSave = vi.fn().mockResolvedValue(undefined);
  const write = vi.spyOn(commands, "writeLocalPreset").mockResolvedValue(null);
  vi.mocked(save).mockResolvedValueOnce(null).mockResolvedValue("C:/shared/preset.json");
  const view = render(Editor, { onSave, showExport: true });
  const header = within(view.getAllByRole("banner")[0]);
  for (const name of ["Eksportuj", "Wczytaj preset", "Zapisz preset"]) {
    expect(header.getByRole("button", { name })).toBeVisible();
  }
  await openSection(view, "Ramka");
  await fireEvent.input(view.getByLabelText("Nazwa"), { target: { value: "Improved" } });
  await fireEvent.click(view.getByRole("button", { name: "Eksportuj" }));
  await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
  expect(write).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole("button", { name: "Eksportuj" }));
  await waitFor(() => expect(write).toHaveBeenCalledOnce());
  expect(write.mock.calls[0][0].rois[0].name).toBe("Improved");
  expect(write.mock.calls[0][1]).toBe("C:/shared/preset.json");
  expect(onSave).not.toHaveBeenCalled();
});

test("custom signal RGB is saved through the normal path and invalid input keeps the colour", async () => {
  const write = vi.spyOn(commands, "writeLocalPreset").mockResolvedValue(null);
  vi.mocked(save).mockResolvedValue("C:/preset.json");
  // No frame is loaded: the manual RGB field must still edit the saved RGB tuple.
  const view = render(Editor);
  const color = await openSection(view, "Kolor");
  await fireEvent.click(color.getByRole("switch"));
  await fireEvent.click(view.getByRole("button", { name: "Dodaj ręcznie szukany kolor" }));
  await fireEvent.click(view.getByRole("button", { name: /Zmień: Kolor 1/ }));

  const custom = view.getByLabelText("Własny kolor (RGB)");
  await fireEvent.input(custom, { target: { value: "xyz" } });
  expect(view.getByRole("alert")).toHaveTextContent(/trzy liczby 0–255/);
  await fireEvent.click(view.getByRole("button", { name: "Zastosuj" }));
  expect(view.getByRole("dialog")).toBeInTheDocument();
  expect(view.getByRole("button", { name: /Zmień: Kolor 1/ })).toHaveAccessibleName(
    /255\/255\/255/,
  );

  await fireEvent.input(custom, { target: { value: "18/171/52" } });
  await fireEvent.click(view.getByRole("button", { name: "Zastosuj" }));
  await fireEvent.click(view.getByRole("button", { name: "Zapisz preset" }));
  await waitFor(() => expect(write).toHaveBeenCalledOnce());
  expect(write.mock.calls[0][0].rois[0].signal_detection?.signals?.[0].color).toEqual([
    18, 171, 52,
  ]);
});

test("full screen keeps the live sampler, and Escape ends sampling before it closes the view", async () => {
  stubFrameDecoding();
  vi.mocked(open).mockResolvedValue(["C:/screen.png"]);
  vi.spyOn(commands, "devLoadImageFile").mockResolvedValue("png");
  vi.spyOn(commands, "devRoiPreviewFromImage").mockResolvedValue({
    after_png: "",
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: false,
    signal_pixel_count: 0,
    signal_pixel_counts: [0],
    signal_diagnostics: null,
  });
  const preset: Preset = {
    rois: [
      {
        name: "Subtitle",
        rect: { x: 0.1, y: 0.2, width: 0.6, height: 0.5 },
        signal_detection: {
          signals: [{ color: [255, 255, 255], tolerance: 16 }],
          combinator: "any",
          min_signal_pixels: 32,
        },
      },
    ],
  };
  const view = render(Editor, { initialPreset: preset });
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj zrzuty z gry" }));
  await waitFor(() => expect(view.getByRole("img", { name: "Podgląd" })).toBeInTheDocument());

  await openSection(view, "Kolor");
  await fireEvent.click(view.getByRole("button", { name: "Pobierz ponownie ze zrzutu: Kolor 1" }));
  const baseSampler = await view.findByRole("button", {
    name: "Pobieranie koloru ze zrzutu: Kolor 1",
  });
  await waitFor(() => expect(baseSampler).toHaveFocus());

  await fireEvent.click(view.getByRole("button", { name: "Pełny ekran" }));
  expect(
    view.getAllByRole("button", { name: "Pobieranie koloru ze zrzutu: Kolor 1" }),
  ).toHaveLength(1);
  await fireEvent.keyDown(baseSampler, { key: "Escape" });
  await waitFor(() =>
    expect(view.queryByRole("button", { name: "Pobieranie koloru ze zrzutu: Kolor 1" })).toBeNull(),
  );
  expect(view.getByRole("button", { name: "Zamknij pełny ekran" })).toBeInTheDocument();
  await fireEvent.keyDown(window, { key: "Enter" });
  expect(view.getByRole("button", { name: "Zamknij pełny ekran" })).toBeInTheDocument();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(view.getByRole("button", { name: "Pełny ekran" })).toBeInTheDocument();

  // Opening other controls ends a sample nobody can see the controls of.
  await fireEvent.click(view.getByRole("button", { name: "Pobierz ponownie ze zrzutu: Kolor 1" }));
  await view.findByRole("button", { name: "Pobieranie koloru ze zrzutu: Kolor 1" });
  await openSection(view, "Obraz");
  expect(view.queryByRole("button", { name: /^Pobieranie koloru ze zrzutu/ })).toBeNull();
});

function stubFrameDecoding() {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(500);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 1000, 500),
  );
  vi.stubGlobal(
    "Image",
    class {
      width = 800;
      height = 600;
      naturalWidth = 800;
      naturalHeight = 600;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(_value: string) {
        queueMicrotask(() => this.onload?.());
      }
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    drawImage: vi.fn(),
    getImageData: vi.fn(() => ({ data: new Uint8ClampedArray([18, 52, 86, 255]) })),
  } as never);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:image/png;base64,thumb");
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue({ blob: async () => new Blob(["png"]) }));
  URL.createObjectURL = vi.fn(() => "blob:thumb");
  URL.revokeObjectURL = vi.fn();
}

test("export reports a failed write and the button is hidden unless requested", async () => {
  vi.spyOn(commands, "writeLocalPreset").mockRejectedValue("disk full");
  vi.mocked(save).mockResolvedValue("C:/preset.json");
  const view = render(Editor, { onSave: vi.fn(), showExport: true });
  await fireEvent.click(view.getByRole("button", { name: "Eksportuj" }));
  expect(await view.findByRole("alert")).toHaveTextContent("disk full");
  view.unmount();
  const plain = render(Editor, { onSave: vi.fn() });
  expect(plain.queryByRole("button", { name: "Eksportuj" })).not.toBeInTheDocument();
});

test("the screenshot stays editable while settings, views and the test change around it", async () => {
  stubFrameDecoding();
  vi.mocked(open).mockResolvedValue(["C:/screen.png"]);
  vi.spyOn(commands, "devLoadImageFile").mockResolvedValue("png");
  let blocked = false;
  const preview = vi
    .spyOn(commands, "devRoiPreviewFromImage")
    .mockImplementation(async (_image, _roi, _settings, runOcr) => ({
      after_png: "",
      recognized:
        runOcr && !blocked
          ? [{ text: "Przykładowy napis.", confidence: 0.9, bbox: null, appearance: null }]
          : [],
      rejected_text: null,
      rejected_reason: null,
      rejected_confidence: null,
      ocr_error: null,
      appearance_rejected: [],
      signal_blocked: blocked,
      signal_pixel_count: 7,
      signal_pixel_counts: [7],
      signal_diagnostics: null,
    }));
  const onSave = vi.fn().mockResolvedValue(undefined);
  const view = render(Editor, { onSave, saveHint: "Preset trafi do paczki." });
  const corners = () => view.queryAllByRole("button", { name: /^Róg ramki/ });
  const button = (name: string | RegExp) => view.getByRole("button", { name });
  const testButton = () => button("Test zrzutów");
  const closeTest = () => openSection(view, "Ramka");

  expect(view.queryByRole("group", { name: "Powiększenie zrzutu" })).toBeNull();
  await fireEvent.click(button("Wczytaj zrzuty z gry"));
  await view.findByRole("img", { name: "Podgląd" });
  expect(corners()).toHaveLength(4);
  // The read is a page of the bottom bar, shown in place of the settings.
  await fireEvent.click(button("Odczyt"));
  expect(view.getByText("Przeciągnij po zrzucie, aby objąć napis ramką.")).toBeVisible();
  await fireEvent.click(button("Widać napis"));

  // Sections are opened in any order.
  await openSection(view, "Kolor");
  expect(view.queryByRole("group", { name: "Widok zrzutu" })).toBeNull();
  await fireEvent.click(view.getByRole("switch", { name: "Maska kolorów" }));
  await fireEvent.click(button("Dodaj ręcznie szukany kolor"));
  // The switch beside the colours and the toolbar show the same view.
  const maskSwitch = view.getByRole("switch", { name: "Pokaż maskę na zrzucie" });
  await fireEvent.click(maskSwitch);
  expect(button("Maska")).toHaveAttribute("aria-pressed", "true");
  await fireEvent.click(button("Ramka"));
  expect(maskSwitch).toHaveAttribute("aria-checked", "false");
  await fireEvent.click(button("Maska"));
  expect(button("Maska")).toHaveAttribute("aria-pressed", "true");
  expect(corners()).toHaveLength(4);
  await openSection(view, "Ramka");
  await fireEvent.input(view.getByLabelText("Nazwa"), { target: { value: "Dialog" } });

  // Choosing an operation shows its effect; other settings bring the frame back.
  await openSection(view, "Obraz");
  await fireEvent.click(view.getByRole("radio", { name: /^Małe litery/ }));
  expect(button("Przed i po")).toHaveAttribute("aria-pressed", "true");
  expect(corners()).toHaveLength(0);
  await fireEvent.click(button("Ramka"));
  expect(corners()).toHaveLength(4);
  await fireEvent.click(view.getByRole("radio", { name: /^Bez obróbki/ }));
  expect(view.queryByRole("button", { name: "Przed i po" })).toBeNull();

  await fireEvent.click(button("Pokaż ramkę z bliska"));
  await fireEvent.click(button("Powiększ"));
  await fireEvent.click(button("Pomniejsz"));
  await fireEvent.click(button(/^Pokaż cały zrzut/));
  expect(button("Pokaż cały zrzut, teraz 100%")).toBeInTheDocument();

  await fireEvent.click(button("Odczyt"));
  await fireEvent.click(button("Odczytaj tekst"));
  expect(await view.findByText("Przykładowy napis.")).toBeVisible();
  expect(preview.mock.calls.some(([, roi, , runOcr]) => runOcr && roi.name === "Dialog")).toBe(
    true,
  );

  // The answer beside the read turns it into a verdict.
  expect(view.getByTestId("read-verdict")).toHaveTextContent("Napis odczytany");
  expect(view.getByTestId("read-summary")).toHaveTextContent("Napis odczytany");

  await fireEvent.click(testButton());
  const sheet = within(await view.findByRole("region", { name: "Test zrzutów" }));
  expect(view.getByText("Preset trafi do paczki.")).toBeVisible();
  await fireEvent.click(sheet.getByRole("button", { name: "Testuj wszystkie zrzuty" }));
  expect(await sheet.findByText("Napis odczytany")).toBeVisible();
  expect(button("Zrzut 1: screen.png, Napis odczytany")).toBeInTheDocument();
  expect(testButton()).toHaveTextContent("1 bez problemu");
  await closeTest();

  // A change makes the test outdated, also on the thumbnails.
  const dialogue = await openSection(view, "Dialogi");
  await fireEvent.click(dialogue.getByRole("switch", { name: "Imię z dwukropkiem" }));
  expect(testButton()).toHaveTextContent("do powtórzenia");
  expect(button("Zrzut 1: screen.png")).toBeInTheDocument();

  // A problem leads to its settings, also from hidden settings.
  blocked = true;
  await fireEvent.click(testButton());
  const again = within(await view.findByRole("region", { name: "Test zrzutów" }));
  await fireEvent.click(again.getByRole("button", { name: "Testuj wszystkie zrzuty" }));
  await waitFor(() => expect(testButton()).toHaveTextContent("1 z problemem"));
  await fireEvent.click(again.getByRole("button", { name: "Popraw szukane kolory" }));
  await waitFor(() => expect(button(/^Kolor 1 kolor/)).toHaveFocus());
  expect(view.queryByRole("region", { name: "Test zrzutów" })).toBeNull();
  await fireEvent.click(button("Ukryj ustawienia"));
  expect(button("Pokaż ustawienia")).toHaveAttribute("aria-expanded", "false");
  // The read's button brings the hidden panel back.
  await fireEvent.click(button("Odczyt"));
  expect(button("Ukryj ustawienia")).toHaveAttribute("aria-expanded", "true");
  await fireEvent.click(button("Ukryj ustawienia"));
  await fireEvent.click(button("Odczyt"));
  await fireEvent.click(button("Odczytaj tekst"));
  const verdict = within(await view.findByTestId("read-verdict"));
  expect(verdict.getByText("Nie odczytano napisu")).toBeVisible();
  await fireEvent.click(verdict.getByRole("button", { name: "Popraw szukane kolory" }));
  await waitFor(() => expect(button("Ukryj ustawienia")).toHaveAttribute("aria-expanded", "true"));

  await fireEvent.click(button("Zapisz preset"));
  await waitFor(() => expect(onSave).toHaveBeenCalledOnce());
  expect(onSave.mock.calls[0][0].rois[0]).toMatchObject({
    name: "Dialog",
    signal_detection: { signals: [{ color: [255, 255, 255] }] },
  });
  // One long walk through the whole editor: under a second locally, but over
  // the 5 s default on CI's two-vCPU runner with coverage.
}, 20_000);

test("screenshots are imported in batches and remain available after a cancelled or failed import", async () => {
  stubFrameDecoding();
  const loadImage = vi.spyOn(commands, "devLoadImageFile").mockResolvedValue("png");
  const monitors = vi.spyOn(commands, "listMonitors");
  const windows = vi.spyOn(commands, "listWindows");
  vi.spyOn(commands, "devRoiPreviewFromImage").mockResolvedValue({
    after_png: "",
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: false,
    signal_pixel_count: 0,
    signal_pixel_counts: [],
    signal_diagnostics: null,
  });
  vi.mocked(open)
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce([])
    .mockResolvedValueOnce(["C:/dialog.png", "C:/bez-napisu.jpg"])
    .mockRejectedValueOnce("Dialog failed")
    .mockResolvedValueOnce(["C:/drugi-dialog.png"]);

  const view = render(Editor);
  const importShots = () =>
    fireEvent.click(view.getByRole("button", { name: /^(Wczytaj zrzuty z gry|Dodaj zrzuty)$/ }));
  expect(monitors).not.toHaveBeenCalled();
  expect(windows).not.toHaveBeenCalled();
  expect(view.queryByRole("button", { name: "Przechwyć jako klatkę" })).not.toBeInTheDocument();
  await importShots();
  await importShots();
  expect(loadImage).not.toHaveBeenCalled();

  await importShots();
  await view.findByRole("button", { name: /^Zrzut \d: dialog.png/ });
  expect(view.getByRole("button", { name: /^Zrzut \d: bez-napisu.jpg/ })).toBeVisible();
  expect(open).toHaveBeenLastCalledWith(expect.objectContaining({ multiple: true }));
  expect(loadImage.mock.calls).toEqual([["C:/dialog.png"], ["C:/bez-napisu.jpg"]]);

  await importShots();
  expect(await view.findByRole("alert")).toHaveTextContent("Dialog failed");
  expect(view.getByRole("button", { name: /^Zrzut \d: dialog.png/ })).toBeVisible();
  await importShots();
  expect(await view.findByRole("button", { name: /^Zrzut \d: drugi-dialog.png/ })).toBeVisible();
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Usuń zrzut dialog.png" }));
  expect(view.queryByRole("button", { name: /^Zrzut \d: dialog.png/ })).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Przywróć zrzut" }));
  expect(view.getByRole("button", { name: /^Zrzut 1: dialog.png/ })).toBeVisible();
  expect(view.queryByRole("button", { name: "Przywróć zrzut" })).toBeNull();
});

test("tips start folded, stay open once opened, and work without storage", async () => {
  const tips = (column: View, expanded: boolean) =>
    column.getByRole("button", { name: "Wskazówki", expanded });
  const first = render(Editor);
  const frame = await openSection(first, "Ramka");
  await fireEvent.click(tips(frame, false));
  expect(first.getByText(/^Zostaw miejsce na dwie/)).toBeVisible();
  first.unmount();
  const second = render(Editor);
  await fireEvent.click(tips(await openSection(second, "Kolor"), true));
  second.unmount();

  const blocked = () => {
    throw new Error("storage blocked");
  };
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(blocked);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(blocked);
  const third = render(Editor);
  const thirdFrame = await openSection(third, "Ramka");
  await fireEvent.click(tips(thirdFrame, false));
  expect(tips(thirdFrame, true)).toBeInTheDocument();
});

test("unsaved settings can be undone and are not lost by leaving", async () => {
  vi.mocked(goto).mockClear();
  const onSave = vi.fn().mockResolvedValue(undefined);
  const onDraft = vi.fn();
  const view = render(Editor, { onSave, onDraft });
  const guard = vi.mocked(beforeNavigate).mock.lastCall![0];
  const url = new URL("http://localhost/session");
  const navigate = (willUnload = false) => {
    const cancel = vi.fn();
    guard({ cancel, willUnload, to: { url } } as never);
    return cancel;
  };
  expect(navigate()).not.toHaveBeenCalled();
  expect(unsavedWork.exists).toBe(false);
  expect(view.getByRole("button", { name: "Cofnij" })).toBeDisabled();

  await openSection(view, "Kolor");
  const mask = () => view.getByRole("switch", { name: "Maska kolorów" });
  await fireEvent.click(mask());
  expect(onDraft.mock.lastCall?.[0].rois[0].signal_detection).not.toBeNull();
  await fireEvent.keyDown(mask(), { key: "z", ctrlKey: true });
  expect(mask()).not.toBeChecked();
  expect(onDraft).toHaveBeenLastCalledWith(null);
  await fireEvent.keyDown(mask(), { key: "y", ctrlKey: true });
  expect(mask()).toBeChecked();

  expect(unsavedWork.exists).toBe(true);
  expect(navigate(true)).not.toHaveBeenCalled();
  expect(navigate()).toHaveBeenCalledOnce();
  await fireEvent.click(await view.findByRole("button", { name: "Zostań" }));
  expect(goto).not.toHaveBeenCalled();

  await fireEvent.click(view.getByRole("button", { name: "Zapisz preset" }));
  expect(await view.findByRole("button", { name: "Zapisano" })).toBeInTheDocument();
  expect(navigate()).not.toHaveBeenCalled();
  expect(unsavedWork.exists).toBe(false);

  // A text field keeps its own undo.
  await openSection(view, "Ramka");
  const name = view.getByLabelText("Nazwa");
  await fireEvent.input(name, { target: { value: "Inna" } });
  await fireEvent.keyDown(name, { key: "z", ctrlKey: true });
  expect(name).toHaveValue("Inna");
  expect(view.getByRole("button", { name: "Zapisz preset" })).toBeInTheDocument();
  expect(navigate()).toHaveBeenCalledOnce();
  await fireEvent.click(await view.findByRole("button", { name: "Wyjdź bez zapisywania" }));
  expect(goto).toHaveBeenCalledWith(url);
  expect(navigate()).not.toHaveBeenCalled();
});

test("a draft from an earlier visit reopens as unsaved changes over the saved preset", async () => {
  const roi = (name: string): Preset => ({
    rois: [{ name, rect: { x: 0, y: 0.5, width: 1, height: 0.5 } }],
  });
  const onDraft = vi.fn();
  const view = render(Editor, { initialPreset: roi("zapisany"), draft: roi("szkic"), onDraft });
  await openSection(view, "Ramka");
  expect(view.getByLabelText("Nazwa")).toHaveValue("szkic");
  expect(onDraft.mock.lastCall?.[0].rois[0].name).toBe("szkic");
  await fireEvent.click(view.getByRole("button", { name: "Cofnij" }));
  expect(view.getByLabelText("Nazwa")).toHaveValue("zapisany");
  expect(view.getByRole("button", { name: "Cofnij" })).toBeDisabled();
});

test("screenshots at two resolutions lead from the test to the interface size, and fix it", async () => {
  stubFrameDecoding();
  // Two screenshots of one game at 1280×720 and 2560×1440.
  const sizes: Record<string, [number, number]> = { small: [1280, 720], big: [2560, 1440] };
  vi.stubGlobal(
    "Image",
    class {
      width = 0;
      height = 0;
      naturalWidth = 0;
      naturalHeight = 0;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(value: string) {
        const [w, h] = value.includes("big") ? sizes.big : sizes.small;
        this.width = this.naturalWidth = w;
        this.height = this.naturalHeight = h;
        queueMicrotask(() => this.onload?.());
      }
    },
  );
  vi.mocked(open).mockResolvedValue(["C:/small.png", "C:/big.png"]);
  vi.spyOn(commands, "devLoadImageFile").mockImplementation(async (path) =>
    path.includes("big") ? "big" : "small",
  );
  // The game's subtitles are 24 px tall at both resolutions: a fixed-size UI.
  vi.spyOn(commands, "devRoiPreviewFromImage").mockImplementation(async (image, roi) => {
    const [w, h] = image.includes("big") ? sizes.big : sizes.small;
    const crop = mapSpecToFramePx(roi.rect, roi.geometry ?? { mode: "stretch" }, w, h);
    return {
      after_png: "",
      recognized: [
        {
          text: "Napis.",
          confidence: 0.9,
          bbox: null,
          appearance: { height_ratio: 24 / crop.height } as never,
        },
      ],
      rejected_text: null,
      rejected_reason: null,
      rejected_confidence: null,
      ocr_error: null,
      appearance_rejected: [],
      signal_blocked: false,
      signal_pixel_count: 0,
      signal_pixel_counts: [],
      signal_diagnostics: null,
    };
  });
  const view = render(Editor, { onSave: vi.fn() });
  const button = (name: string | RegExp) => view.getByRole("button", { name });

  await fireEvent.click(button("Wczytaj zrzuty z gry"));
  await view.findByRole("img", { name: "Podgląd" });
  for (const shot of [/^Zrzut 1: small\.png/, /^Zrzut 2: big\.png/]) {
    await fireEvent.click(button(shot));
    await fireEvent.click(button("Widać napis"));
  }
  // Anchor the area on the large screenshot first, as a new preset does.
  await openSection(view, "Ramka");
  const notice = view.queryByTestId("stretch-notice");
  if (notice) await fireEvent.click(within(notice).getByRole("button", { name: /^Zakotwicz/ }));

  await fireEvent.click(button("Test zrzutów"));
  await fireEvent.click(button("Testuj wszystkie zrzuty"));
  const problem = await view.findByTestId("scaling-problem");
  expect(problem).toHaveTextContent("24 px na 1280×720 i 24 px na 2560×1440");

  // The repair lands on the control itself, not on a folded section.
  await fireEvent.click(within(problem).getByRole("button", { name: "Pokaż w Ramce" }));
  await waitFor(() => expect(button("Rosną z rozdzielczością")).toHaveFocus());

  // Or the test applies the fix itself.
  await fireEvent.click(button("Test zrzutów"));
  await fireEvent.click(button("Ustaw „Zawsze tyle samo pikseli”"));
  await openSection(view, "Ramka");
  expect(button("Zawsze tyle samo pikseli")).toHaveAttribute("aria-pressed", "true");
});

test("a screenshot is captured from the monitor, picked when there are several", async () => {
  stubFrameDecoding();
  usePlatform();
  vi.spyOn(commands, "devRoiPreviewFromImage").mockResolvedValue({
    after_png: "",
    recognized: [],
    rejected_text: null,
    rejected_reason: null,
    rejected_confidence: null,
    ocr_error: null,
    appearance_rejected: [],
    signal_blocked: false,
    signal_pixel_count: 0,
    signal_pixel_counts: [],
    signal_diagnostics: null,
  });
  const capture = vi.spyOn(commands, "devCaptureFrameFor").mockResolvedValue("png");
  const monitors = vi.spyOn(commands, "listMonitors");
  const screen = (id: number, primary: boolean) => ({
    id,
    name: `Monitor ${id}`,
    width: 1920,
    height: 1080,
    is_primary: primary,
  });
  const view = render(Editor);
  const captureButton = () => view.getAllByRole("button", { name: /Zrzut z monitora/ })[0];

  // One monitor is captured at once.
  monitors.mockResolvedValueOnce([screen(1, true)]);
  await fireEvent.click(captureButton());
  await view.findByRole("img", { name: "Podgląd" });
  expect(capture).toHaveBeenLastCalledWith({ kind: "primary" });

  // Several are listed first.
  monitors.mockResolvedValueOnce([screen(1, true), screen(2, false)]);
  await fireEvent.click(captureButton());
  const list = within(await view.findByRole("list", { name: "Monitory" }));
  await fireEvent.click(list.getByRole("button", { name: /Monitor 2/ }));
  await waitFor(() => expect(capture).toHaveBeenLastCalledWith({ kind: "monitor", id: 2 }));
  expect(await view.findByRole("button", { name: /^Zrzut 2: Monitor 2/ })).toBeInTheDocument();

  // A failure is said beside the button; no monitor is said too.
  capture.mockRejectedValueOnce("busy");
  monitors.mockResolvedValueOnce([screen(1, true)]);
  await fireEvent.click(captureButton());
  expect(await view.findByText(/Nie udało się zrobić zrzutu. busy/)).toBeInTheDocument();
  monitors.mockResolvedValueOnce([]);
  await fireEvent.click(captureButton());
  expect(await view.findByText("Nie znaleziono monitora.")).toBeInTheDocument();
  monitors.mockRejectedValueOnce("denied");
  await fireEvent.click(captureButton());
  expect(await view.findByText(/Nie udało się odczytać monitorów. denied/)).toBeInTheDocument();
});
