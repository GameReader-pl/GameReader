import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import OcrReadPanel from "#lib/components/preset-editor/ocr-read-panel.svelte";
import VerifyResults from "#lib/components/preset-editor/verify-results-panel.svelte";
import FrameStrip from "#lib/components/preset-editor/frame-thumbnail-strip.svelte";
import StepParam from "#lib/components/preset-editor/step-param-control.svelte";
import PipelinePreview from "#lib/components/session-wizard/pipeline-preview.svelte";
import { repairFor } from "#lib/components/preset-editor/frame-outcome.ts";
import type { RoiPreset, RoiPreviewResult } from "#lib/bindings.ts";

const result = (patch: Partial<RoiPreviewResult> = {}): RoiPreviewResult => ({
  after_png: "after",
  recognized: [],
  rejected_text: null,
  rejected_confidence: null,
  rejected_reason: null,
  ocr_error: null,
  appearance_rejected: [],
  signal_blocked: false,
  signal_pixel_count: 0,
  signal_pixel_counts: [],
  signal_diagnostics: null,
  ...patch,
});

test("OCR panel distinguishes loading, failed, blocked, empty and recognized previews", async () => {
  const onReadOcr = vi.fn();
  const view = render(OcrReadPanel, {
    loading: false,
    result: null,
    error: null,
    multiLine: false,
    onReadOcr,
  });
  expect(view.getByText(/Odczytaj tekst z zaznaczonego obszaru/)).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Odczytaj tekst" }));
  expect(onReadOcr).toHaveBeenCalledOnce();
  await view.rerender({ loading: true });
  expect(view.getByRole("button", { name: "Czytam…" })).toBeDisabled();
  await view.rerender({ loading: false, error: "Capture failed" });
  expect(view.getByRole("alert")).toHaveTextContent("Capture failed");
  await view.rerender({
    error: null,
    result: result({ signal_blocked: true, signal_pixel_count: 4 }),
  });
  expect(view.getByText(/pasuje 4 px/)).toBeInTheDocument();
  await view.rerender({ result: result({ ocr_error: "Model unavailable" }) });
  expect(view.getByText("Model unavailable")).toBeInTheDocument();
  await view.rerender({ result: result() });
  expect(view.getByText("Nie znaleziono tekstu w ramce.")).toBeInTheDocument();
  await view.rerender({
    result: result({
      recognized: [{ text: "Hello", confidence: 0.92, bbox: null, appearance: null }],
    }),
    multiLine: true,
  });
  expect(view.getByText("Hello")).toBeInTheDocument();
  expect(view.getByText("Pewność 92%")).toBeInTheDocument();
  expect(view.getByText(/Podgląd łączy widoczne linie/)).toBeInTheDocument();
  await view.rerender({
    multiLine: false,
    result: result({
      recognized: [{ text: "No score", confidence: null, bbox: null, appearance: null }],
    }),
  });
  expect(view.getByText("Pewność niedostępna")).toBeInTheDocument();
});

test.each([
  ["center_line", null, null, "Odrzucone (poza pasem filtra położenia):"],
  ["too_short", null, null, "Odrzucone (za krótkie):"],
  ["low_confidence", null, null, "Odrzucone (niepewny odczyt):"],
  ["low_confidence", 0.51, null, "Odrzucone (niepewny odczyt: 51,0%):"],
  ["low_confidence", 0.51, 0.75, "Odrzucone (niepewny odczyt: 51,0%, wymagane 75%):"],
] as const)(
  "OCR rejection %s shows the actual reason and thresholds (%s, %s)",
  (reason, confidence, threshold, label) => {
    const view = render(OcrReadPanel, {
      loading: false,
      error: null,
      multiLine: false,
      onReadOcr: vi.fn(),
      confidenceThreshold: threshold,
      result: result({
        rejected_reason: reason,
        rejected_confidence: confidence,
        rejected_text: "Rejected subtitle",
      }),
    });
    expect(view.getByText(label)).toBeInTheDocument();
    expect(view.getByText(/Rejected subtitle/)).toBeInTheDocument();
  },
);

test("the test lists each screenshot's result, what was read and where to fix it", async () => {
  const base = {
    originLabel: "Frame",
    thumbBlobUrl: "blob:frame",
    signalBlocked: false,
    signalPixelCount: 7,
    signalDiagnostics: null,
    signalPixelCounts: [7],
    recognizedCount: 1,
    recognizedText: ["Cześć."],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 12.7,
  };
  const empty = { recognizedCount: 0, recognizedText: [] };
  const onRun = vi.fn(),
    onRepair = vi.fn(),
    onLabel = vi.fn(),
    onSelectFrame = vi.fn();
  const view = render(VerifyResults, {
    results: null,
    progress: null,
    verifying: false,
    blocker: "Najpierw wczytaj zrzuty",
    onRun,
    onSelectFrame,
    onLabel,
    onApplySuggestion: vi.fn(),
    onRepair,
  });
  expect(view.getByRole("button", { name: "Testuj wszystkie zrzuty" })).toBeDisabled();
  expect(view.getByText("Najpierw wczytaj zrzuty")).toBeInTheDocument();
  await view.rerender({ blocker: null });
  await fireEvent.click(view.getByRole("button", { name: "Testuj wszystkie zrzuty" }));
  expect(onRun).toHaveBeenCalledOnce();
  await view.rerender({ verifying: true, progress: { done: 3, total: 4 } });
  expect(view.getByText("Zrzut 3 z 4")).toBeInTheDocument();

  await view.rerender({
    verifying: false,
    labels: { ok: "text", blocked: "text", low: "text", clean: "no_text", junk: "no_text" },
    results: [
      { ...base, frameId: "ok" },
      { ...base, ...empty, frameId: "blocked", signalBlocked: true },
      { ...base, ...empty, frameId: "low", rejectedReason: "low_confidence" },
      { ...base, ...empty, frameId: "clean" },
      { ...base, frameId: "junk" },
      { ...base, ...empty, frameId: "unknown" },
      { ...base, ...empty, frameId: "error", ocrError: "Decode failed" },
    ],
  });
  expect(view.queryByText("Zrzut 3 z 4")).not.toBeInTheDocument();
  expect(view.getByTestId("verify-summary")).toHaveTextContent(
    /Bez problemu: 2\s+Problemy: 4\s+Bez odpowiedzi: 1/,
  );
  expect(view.getAllByText("„Cześć.”")).toHaveLength(2);
  expect(view.getByText("Maska pominęła zrzut (7 px)")).toBeInTheDocument();
  expect(view.getByText("Błąd odczytu: Decode failed")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Popraw szukane kolory" }));
  expect(onRepair).toHaveBeenLastCalledWith("blocked", "color");
  await fireEvent.click(view.getByRole("button", { name: "Popraw czytelność liter" }));
  expect(onRepair).toHaveBeenLastCalledWith("low", "image");
  await fireEvent.click(view.getByRole("button", { name: "Ustaw szukane kolory" }));
  expect(onRepair).toHaveBeenLastCalledWith("junk", "color");
  // Every answer can be corrected here, also one that already has a verdict.
  const answers = view.getAllByRole("button", { name: "Bez napisu" });
  expect(answers).toHaveLength(7);
  await fireEvent.click(answers[5]);
  expect(onLabel).toHaveBeenCalledWith("unknown", "no_text");
  await fireEvent.click(answers[1]);
  expect(onLabel).toHaveBeenLastCalledWith("blocked", "no_text");
  await fireEvent.click(view.getAllByRole("button", { name: "Pokaż zrzut Frame" })[0]);
  expect(onSelectFrame).toHaveBeenCalledWith("ok");

  // Only subtitles tested: the result says what it cannot show.
  const onAddShots = vi.fn();
  expect(view.queryByText(/Nie masz zrzutu bez napisu/)).toBeNull();
  await view.rerender({ labels: { ok: "text" }, onAddShots });
  expect(view.getByText(/Nie masz zrzutu bez napisu/)).toBeVisible();
  await fireEvent.click(view.getByRole("button", { name: "Dodaj zrzut bez napisu" }));
  expect(onAddShots).toHaveBeenCalledOnce();

  // Old results never pass for current ones.
  await view.rerender({ stale: true });
  expect(view.queryByTestId("verify-summary")).toBeNull();
  expect(view.getByRole("status")).toHaveTextContent("Uruchom go ponownie");
});

test.each([
  [{ blocked: true }, "color"],
  [{ appearanceRejected: true }, "filters"],
  [{ reason: "center_line" }, "filters"],
  [{ reason: "speaker_color" }, "dialogue"],
  [{ reason: "low_confidence" }, "image"],
  [{ reason: "too_short" }, undefined],
] as const)("a rejection %o is fixed in section %s", (patch, section) => {
  const rejection = { blocked: false, reason: null, appearanceRejected: false, ...patch };
  expect(repairFor(rejection)?.section).toBe(section);
});

test("the screenshot strip selects and adds screenshots", async () => {
  const onSelectFrame = vi.fn(),
    onAddFrames = vi.fn();
  const frames = [0, 1].map((i) => ({
    id: String(i),
    originLabel: `Frame ${i}`,
    base64: "png",
    thumbBlobUrl: `blob:${i}`,
    width: 800,
    height: 600,
  }));
  const view = render(FrameStrip, {
    frames: [],
    activeFrameId: null,
    addDisabled: false,
    onSelectFrame,
    onAddFrames,
  });
  expect(view.queryByRole("group")).toBeNull();
  await view.rerender({ frames, activeFrameId: "0" });
  expect(view.getByRole("button", { name: "Zrzut 1: Frame 0" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await fireEvent.click(view.getByTitle("Frame 1 · 800×600"));
  expect(onSelectFrame).toHaveBeenLastCalledWith("1");
  await fireEvent.click(view.getByRole("button", { name: "Dodaj zrzuty" }));
  expect(onAddFrames).toHaveBeenCalledOnce();
  await view.rerender({ addDisabled: true });
  expect(view.getByRole("button", { name: "Dodaj zrzuty" })).toBeDisabled();
});

test("generic pipeline controls emit typed toggle, number, slider and select values", async () => {
  const onChange = vi.fn();
  const view = render(StepParam, {
    field: { type: "toggle", key: "enabled", label: "Enabled" },
    value: false,
    onChange,
  });
  await fireEvent.click(view.getByRole("switch"));
  expect(onChange).toHaveBeenLastCalledWith(true);
  await view.rerender({
    field: { type: "int", key: "size", label: "Size", min: 0, max: 20, step: 1, unit: "px" },
    value: 3,
  });
  expect(view.getByRole("spinbutton")).toHaveValue(3);
  await fireEvent.input(view.getByRole("spinbutton"), { target: { value: "7" } });
  expect(onChange).toHaveBeenLastCalledWith(7);
  await view.rerender({
    field: { type: "slider", key: "amount", label: "Amount", min: 0, max: 20, step: 1 },
    value: 3,
  });
  await fireEvent.keyDown(view.getByRole("slider"), { key: "ArrowRight" });
  expect(onChange).toHaveBeenLastCalledWith(4);
  await view.rerender({
    field: {
      type: "select",
      key: "mode",
      label: "Mode",
      options: [
        { value: "a", label: "First" },
        { value: "b", label: "Second" },
      ],
    },
    value: "unknown",
  });
  expect(view.getByRole("combobox")).toHaveTextContent("unknown");
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.click(view.getByRole("option", { name: "Second" }));
  expect(onChange).toHaveBeenLastCalledWith("b");
  await view.rerender({ value: "a" });
  expect(view.getByRole("combobox")).toHaveTextContent("First");
});

test("pipeline preview advances all four steps and adapts HOOK labels", async () => {
  const view = render(PipelinePreview);
  expect(view.getByText("0%")).toBeInTheDocument();
  await view.rerender({ method: "Ocr" });
  expect(view.getByText("25%")).toBeInTheDocument();
  expect(view.getByText("Preset")).toBeInTheDocument();
  await view.rerender({ targetReady: true });
  expect(view.getByText("50%")).toBeInTheDocument();
  await view.rerender({ configReady: true });
  expect(view.getByText("75%")).toBeInTheDocument();
  await view.rerender({ voicePackReady: true });
  expect(view.getByText("100%")).toBeInTheDocument();
  await view.rerender({ method: "Hook" });
  expect(view.getByText("Proces")).toBeInTheDocument();
  expect(view.getByText("Wtyczka")).toBeInTheDocument();
});

test("the OCR panel names the mask's reject reason when diagnostics are present", async () => {
  const diagnostics = {
    union: 70,
    variants: [],
    excluded: 0,
    total: 1000,
    floor: 50,
    ceilings: [null, null],
    verdict: { kind: "below_floor" as const },
  };
  const view = render(OcrReadPanel, {
    loading: false,
    result: result({
      signal_blocked: true,
      signal_pixel_counts: [60, 10],
      signal_diagnostics: diagnostics,
    }),
    error: null,
    multiLine: false,
    signalGate: { combinator: "all" },
    onReadOcr: vi.fn(),
  });
  expect(view.getByText(/pominęła ten zrzut: za mało koloru 2 \(1% < 5%\)/)).toBeInTheDocument();
});

test("frame thumbnails show the verify label the author gave them", () => {
  const frame = {
    id: "a",

    originLabel: "A",
    base64: "png",
    thumbBlobUrl: "blob:a",
    width: 1920,
    height: 1080,
  };
  const view = render(FrameStrip, {
    frames: [frame, { ...frame, id: "b" }, { ...frame, id: "c" }],
    activeFrameId: "a",
    onSelectFrame: vi.fn(),
    onAddFrames: vi.fn(),
    addDisabled: false,
    labels: { a: "text", b: "no_text" },
  });
  expect(view.getAllByTestId("frame-label-badge").map((b) => b.textContent)).toEqual([
    "Napis",
    "Bez napisu",
  ]);
});

test("the test compares resolutions and links a scaling problem to Ramka", async () => {
  const onRepair = vi.fn();
  const shot = (frameId: string, frameWidth: number, frameHeight: number, ratio: number) => ({
    frameId,
    originLabel: "Frame",
    thumbBlobUrl: "blob:frame",
    signalBlocked: false,
    signalPixelCount: 7,
    signalDiagnostics: null,
    signalPixelCounts: [7],
    recognizedCount: 1,
    recognizedText: ["Cześć."],
    rejectedReason: null,
    appearanceRejected: false,
    totalMs: 1,
    frameWidth,
    frameHeight,
    lineHeightRatios: [ratio],
  });
  // Anchored 960×108 px area on 1920×1080; 144 px tall on 2560×1440.
  const roi = {
    name: "napisy",
    rect: { x: 0.25, y: 0.85, width: 0.5, height: 0.1 },
    geometry: {
      mode: "anchored",
      reference: { width: 1920, height: 1080 },
      anchor: "bottom_center",
    },
  } as unknown as RoiPreset;
  const view = render(VerifyResults, {
    results: [shot("a", 1920, 1080, 24 / 108)],
    labels: { a: "text", b: "text" },
    roi,
    progress: null,
    verifying: false,
    onRun: vi.fn(),
    onSelectFrame: vi.fn(),
    onLabel: vi.fn(),
    onApplySuggestion: vi.fn(),
    onRepair,
  });
  expect(view.getByTestId("scaling-hint")).toHaveTextContent("Dodaj zrzut w innej rozdzielczości");
  expect(view.queryByTestId("scaling-problem")).toBeNull();

  // The same 24 px subtitle at 1440p: the interface has a fixed size.
  await view.rerender({
    results: [shot("a", 1920, 1080, 24 / 108), shot("b", 2560, 1440, 24 / 144)],
  });
  expect(view.queryByTestId("scaling-hint")).toBeNull();
  expect(view.getByTestId("scaling-problem")).toHaveTextContent(
    "24 px na 1920×1080 i 24 px na 2560×1440",
  );
  await fireEvent.click(view.getByRole("button", { name: "Pokaż w Ramce" }));
  expect(onRepair).toHaveBeenCalledWith("b", "area", "ui-scale");
  // Each screenshot says its resolution, which the diagnosis talks about.
  expect(view.getByText("2560×1440", { selector: "span" })).toBeInTheDocument();
  // The fix can be made from here, without hunting for it in Ramka.
  expect(view.queryByRole("button", { name: "Ustaw „Zawsze tyle samo pikseli”" })).toBeNull();
  const onSetUiScale = vi.fn();
  await view.rerender({ onSetUiScale });
  await fireEvent.click(view.getByRole("button", { name: "Ustaw „Zawsze tyle samo pikseli”" }));
  expect(onSetUiScale).toHaveBeenCalledWith("fixed");

  // Growing with the screen agrees with the default: nothing to report.
  await view.rerender({
    results: [shot("a", 1920, 1080, 24 / 108), shot("b", 2560, 1440, 32 / 144)],
  });
  expect(view.queryByTestId("scaling-problem")).toBeNull();

  // Stale results say nothing about the current settings.
  await view.rerender({
    results: [shot("a", 1920, 1080, 24 / 108), shot("b", 2560, 1440, 24 / 144)],
    stale: true,
  });
  expect(view.queryByTestId("scaling-problem")).toBeNull();
});
