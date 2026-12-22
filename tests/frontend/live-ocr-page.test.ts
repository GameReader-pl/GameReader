import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor, within } from "@testing-library/svelte";
import Page from "../../src/routes/developer/live-ocr/+page.svelte";
import { commands, type PreviewResult } from "#lib/bindings.ts";
import { open } from "@tauri-apps/plugin-dialog";
vi.mock("@tauri-apps/plugin-dialog");
beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
  vi.spyOn(commands, "getSessionState").mockResolvedValue(null);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 1, name: "Screen", width: 1920, height: 1080, is_primary: true },
    { id: 2, name: "Second", width: 1280, height: 720, is_primary: false },
  ]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([
    { hwnd: 5, title: "Game", app_name: "game.exe", pid: 2, minimized: false, geometry: null },
  ]);
  vi.spyOn(commands, "readLocalPreset").mockResolvedValue({
    rois: [{ name: "Subtitles" }, { name: "Menu" }],
  } as never);
  vi.spyOn(commands, "devReleaseOcrResources").mockResolvedValue(null);
  vi.mocked(open).mockResolvedValue("C:/preset.json");
  vi.spyOn(commands, "devOcrPreview").mockResolvedValue({
    recognized_raw: [{ text: "Hello", confidence: 0.99 }],
    timings: {},
    captured_png: "capture",
    preprocessed_png: "processed",
    capture_ms: 1,
    total_ms: 2,
    rejected_text: "noise",
    rejected_confidence: 0.3,
  } as unknown as PreviewResult);
});

test("live OCR loads a preset, renders recognition and sends edited settings to the next capture", async () => {
  const view = render(Page);
  const once = () => view.getByRole("button", { name: "Uruchom raz" });
  expect(once()).toBeDisabled();
  expect(view.getByText("Brak podglądu")).toBeInTheDocument();
  expect(view.getByText("Wczytaj preset, aby zacząć")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj preset" }));
  await waitFor(() => expect(once()).toBeEnabled());
  expect(view.getByText("preset.json")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.click(view.getByRole("option", { name: "Menu" }));
  await fireEvent.click(once());
  expect(await view.findByText("Hello")).toBeInTheDocument();
  expect(view.getByAltText("Przechwycony ROI")).toHaveAttribute(
    "src",
    "data:image/png;base64,capture",
  );
  expect(view.getByAltText("ROI po preprocessingu")).toBeInTheDocument();
  expect(view.getByText("noise")).toBeInTheDocument();
  expect(view.getByText("klatka 1")).toBeInTheDocument();
  for (const slider of view.getAllByRole("slider"))
    await fireEvent.keyDown(slider, { key: "ArrowRight" });
  await fireEvent.click(once());
  expect(commands.devOcrPreview).toHaveBeenLastCalledWith(
    expect.anything(),
    expect.any(String),
    "Menu",
    expect.objectContaining({
      capture_interval: 260,
      confidence_threshold: 0.86,
      min_text_length: 3,
      emission_similarity: 0.86,
    }),
    { kind: "monitor", id: 1 },
  );
  vi.mocked(commands.devOcrPreview).mockResolvedValue({
    recognized_raw: [],
    timings: {},
    captured_png: "next",
    preprocessed_png: null,
  } as unknown as PreviewResult);
  await fireEvent.click(once());
  expect(await view.findByText(/Klatka odrzucona/)).toBeInTheDocument();
  expect(view.getByText("Hello")).toBeInTheDocument();
  expect(view.getByText("z poprzedniej klatki")).toBeInTheDocument();
  vi.mocked(commands.devOcrPreview).mockRejectedValueOnce({ CaptureFailed: "denied" });
  await fireEvent.click(once());
  expect(await view.findByRole("alert")).toHaveTextContent("denied");
  await fireEvent.click(view.getByRole("button", { name: "Czytaj w pętli" }));
  expect(once()).toBeDisabled();
  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj" }));
  expect(view.getByRole("button", { name: "Czytaj w pętli" })).toBeEnabled();
});

test("monitor and searchable window pickers route capture to the selected target", async () => {
  const view = render(Page);
  await fireEvent.click(await view.findByRole("button", { name: "Monitor 1 (główny)" }));
  expect(view.getByRole("button", { name: "Monitor" })).toHaveAttribute("aria-pressed", "true");
  await fireEvent.click(
    within(view.getByRole("dialog")).getByRole("button", { name: /Monitor 2/ }),
  );
  expect(view.getByRole("button", { name: "Monitor 2" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Okno" }));
  await fireEvent.click(view.getByRole("button", { name: "Wybierz okno…" }));
  await fireEvent.input(view.getByPlaceholderText("Szukaj okna…"), {
    target: { value: "missing" },
  });
  expect(
    within(view.getByRole("dialog")).queryByRole("button", { name: /Game/ }),
  ).not.toBeInTheDocument();
  await fireEvent.input(view.getByPlaceholderText("Szukaj okna…"), { target: { value: "game" } });
  await fireEvent.click(within(view.getByRole("dialog")).getByRole("button", { name: /Game/ }));
  await fireEvent.click(view.getByRole("button", { name: "Wczytaj preset" }));
  await waitFor(() => expect(view.getByRole("button", { name: "Uruchom raz" })).toBeEnabled());
  await fireEvent.click(view.getByRole("button", { name: "Uruchom raz" }));
  expect(commands.devOcrPreview).toHaveBeenCalledWith(
    expect.anything(),
    expect.any(String),
    "Subtitles",
    expect.anything(),
    { kind: "window", hwnd: 5, title: "Game" },
  );
});
