import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import Output from "#lib/components/live-ocr/live-ocr-output.svelte";
import Actions from "#lib/components/live-ocr/live-ocr-action-bar.svelte";
import Params from "#lib/components/live-ocr/live-ocr-param-controls.svelte";
import Warning from "#lib/components/live-ocr/live-ocr-session-warning.svelte";
import { LiveOcrState } from "#lib/components/live-ocr/live-ocr-state.svelte.ts";
import type { PreviewResult, Preset } from "#lib/bindings.ts";

test("OCR output shows empty, rejected, recognized, and stale results with image stages", async () => {
  const base = { confidenceThreshold: 0.85, ready: false };
  const view = render(Output, { ...base, result: null, error: null, recognized: [], stale: false });
  expect(view.getByText(/Wczytaj preset i wybierz ROI/)).toBeInTheDocument();
  await view.rerender({
    ...base,
    ready: true,
    result: null,
    error: null,
    recognized: [],
    stale: false,
  });
  expect(view.getByText(/Kliknij „Uruchom raz”/)).toBeInTheDocument();
  const result = {
    timings: {},
    capture_ms: 1.234,
    total_ms: 5,
    captured_png: "capture",
    preprocessed_png: "processed",
    det_crop_pngs: ["crop"],
    recognized: [{ text: "Hello", confidence: 0.99, bbox: null, appearance: null }],
    rejected_text: "noise",
    rejected_confidence: 0.2,
    rejected_reason: "low_confidence",
  } as unknown as PreviewResult;
  await view.rerender({
    result,
    error: "Capture error",
    recognized: [
      { text: "Hello", confidence: 0.99, bbox: [0, 1, 2, 3], appearance: null },
      { text: "Hel1o", confidence: 0.4, bbox: null, appearance: null },
    ],
    stale: true,
  });
  expect(view.getByRole("alert")).toHaveTextContent("Capture error");
  expect(view.getAllByText("Hello")).toHaveLength(2);
  expect(view.getByText("z poprzedniej klatki")).toBeInTheDocument();
  expect(view.getByText("noise")).toBeInTheDocument();
  expect(view.getByText(/niepewny odczyt/)).toBeInTheDocument();
  expect(view.getByText("poniżej progu")).toBeInTheDocument();
  expect(view.getByText("0.400")).toHaveClass("text-warning");
  expect(view.getByText("1.23 ms")).toBeInTheDocument();
  expect(view.getByAltText("Fragment 1")).toHaveAttribute("src", "data:image/png;base64,crop");
  await view.rerender({
    ...base,
    result: {
      ...result,
      recognized: [],
      preprocessed_png: null,
      det_crop_pngs: [],
      rejected_text: null,
    },
    recognized: [],
    stale: false,
    error: null,
  });
  expect(view.getByText("Jeszcze nic nie rozpoznano.")).toBeInTheDocument();
  expect(view.getByText(/Klatka odrzucona/)).toBeInTheDocument();
  expect(view.getByText("nic w tej klatce")).toBeInTheDocument();
  expect(view.getByText(/nie znalazła/)).toBeInTheDocument();
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
});

test("OCR action buttons enforce session and running states", async () => {
  const state = new LiveOcrState();
  const once = vi.spyOn(state, "runOnce").mockResolvedValue();
  const toggle = vi.spyOn(state, "toggleLoop").mockImplementation(() => {});
  const view = render(Actions, { state });
  expect(view.getByRole("button", { name: "Uruchom raz" })).toBeDisabled();
  expect(view.getByText("Wczytaj preset, aby zacząć")).toBeInTheDocument();
  state.preset = { rois: [] } as Preset;
  state.roiName = "subtitles";
  await tick();
  await fireEvent.click(view.getByRole("button", { name: "Uruchom raz" }));
  expect(once).toHaveBeenCalledOnce();
  await fireEvent.click(view.getByRole("button", { name: "Czytaj w pętli" }));
  expect(toggle).toHaveBeenCalledOnce();
  expect(view.getByText("Gotowy")).toBeInTheDocument();
  state.looping = true;
  await tick();
  expect(view.getByText("Pętla co 250 ms")).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Zatrzymaj" })).toBeEnabled();
  expect(view.getByRole("button", { name: "Uruchom raz" })).toBeDisabled();
  state.sessionActive = true;
  await tick();
  expect(view.getByRole("button", { name: "Zatrzymaj" })).toBeDisabled();
  expect(view.getByText("Sesja używa OCR")).toBeInTheDocument();
});

test("OCR parameter sliders update state and display through keyboard interaction", async () => {
  const state = new LiveOcrState();
  const view = render(Params, { state });
  for (const slider of view.getAllByRole("slider"))
    await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(state.captureInterval).toBe(260);
  expect(state.confidenceThreshold).toBe(0.86);
  expect(state.minTextLength).toBe(3);
  expect(state.emissionSimilarity).toBe(0.86);
  expect(view.getByText("260")).toBeInTheDocument();
});

test("session warning is shown only while OCR is occupied", async () => {
  const view = render(Warning, { show: false });
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
  await view.rerender({ show: true });
  expect(view.getByRole("alert")).toHaveTextContent("Zatrzymaj sesję");
});
