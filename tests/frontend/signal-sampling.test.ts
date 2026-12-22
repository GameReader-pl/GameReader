import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import Canvas from "#lib/components/preset-editor/roi-canvas.svelte";
import { blankEditorRoi, toPreset } from "#lib/components/preset-editor/editor-roi.ts";
import type { SignalSamplingTarget } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";
import { clearFrameBufferCache } from "#lib/components/preset-editor/frame-buffer.ts";

let sourceWidth = 2000;
let sourceHeight = 1000;
let decodedWidth = 2000;
let decodedHeight = 1000;
let failDecode = false;
let pendingLoad: (() => void) | null = null;
let getImageData: ReturnType<typeof vi.fn>;
let drawImage: ReturnType<typeof vi.fn>;

function finishPendingLoad() {
  pendingLoad?.();
}

const roi = toPreset(blankEditorRoi("Subtitle", { x: 0.1, y: 0.2, width: 0.6, height: 0.5 }));

const target = (patch: Partial<SignalSamplingTarget> = {}): SignalSamplingTarget => ({
  token: 7,
  frameId: "frame",
  roiIdx: 0,
  list: "signal",
  signalIdx: 0,
  signalNumber: 1,
  append: false,
  label: "Kolor 1",
  expectedColor: [255, 255, 255],
  expectedTolerance: 16,
  expectedSignal: { color: [255, 255, 255], tolerance: 16 },
  ...patch,
});

function renderSampling(
  onSignalSample = vi.fn(),
  onCancelSignalSampling = vi.fn(),
  sampling: SignalSamplingTarget | null = target(),
) {
  return render(Canvas, {
    imageBase64: "source",
    imageWidth: sourceWidth,
    imageHeight: sourceHeight,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: { before: "before", after: "after" },
    mode: "preprocessing",
    onRoiRectChange: vi.fn(),
    sampling,
    onSignalSample,
    onCancelSignalSampling,
  });
}

async function waitUntilReady(view: ReturnType<typeof renderSampling>) {
  await waitFor(() =>
    expect(view.getByText(/Shift\+klik dodaje kolejne punkty/)).toBeInTheDocument(),
  );
  return view.getByRole("button", {
    name: "Pobieranie koloru ze zrzutu: Kolor 1",
  });
}

// The canvas keeps 10 px around the image for corner handles, so this box puts
// the image at exactly 0,0 with 1000×500 px.
beforeEach(() => {
  clearFrameBufferCache();
  sourceWidth = 2000;
  sourceHeight = 1000;
  decodedWidth = 2000;
  decodedHeight = 1000;
  failDecode = false;
  pendingLoad = null;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1020);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(520);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(-10, -10, 1020, 520),
  );
  vi.stubGlobal(
    "Image",
    class {
      width = decodedWidth;
      height = decodedHeight;
      naturalWidth = decodedWidth;
      naturalHeight = decodedHeight;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(_value: string) {
        const complete = () => (failDecode ? this.onerror?.() : this.onload?.());
        if (pendingLoad !== null) pendingLoad = complete;
        else Promise.resolve().then(complete);
      }
    },
  );
  drawImage = vi.fn();
  getImageData = vi.fn(() => ({ data: new Uint8ClampedArray([18, 52, 86, 255]) }));
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    drawImage,
    getImageData,
  } as never);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

test("sampling shows the raw frame, hides competing canvas interactions and reads one source pixel", async () => {
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  expect(view.getByRole("img", { name: "Podgląd" })).toHaveAttribute(
    "src",
    "data:image/png;base64,source",
  );
  expect(view.queryByRole("slider")).toBeNull();
  expect(view.queryAllByRole("button", { name: /Corner handle/ })).toHaveLength(0);

  const surface = await waitUntilReady(view);
  expect(surface).toHaveAttribute("aria-busy", "false");
  expect(view.getByText("Kliknij na zrzucie: Kolor 1")).toBeInTheDocument();
  expect(surface).toHaveFocus();
  expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0);

  surface.blur();
  await fireEvent.pointerDown(surface, { clientX: 500, clientY: 250 });
  expect(surface).toHaveFocus();

  await fireEvent.mouseMove(surface, { clientX: 500, clientY: 250 });
  expect(view.getByText("x 1000 · y 500 px")).toBeInTheDocument();
  await fireEvent.mouseLeave(surface);
  expect(view.getByText("x 1000 · y 500 px")).toBeInTheDocument();
  await fireEvent.click(surface, { clientX: 500, clientY: 250 });
  expect(getImageData).toHaveBeenCalledWith(1000, 500, 1, 1);
  expect(onSignalSample).toHaveBeenCalledWith(7, [18, 52, 86], null);
});

test("leaving the image preserves the last pixel for arrow-key sampling", async () => {
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);

  await fireEvent.mouseMove(surface, { clientX: 750, clientY: 250 });
  expect(view.getByText("x 1500 · y 500 px")).toBeInTheDocument();
  await fireEvent.mouseLeave(surface);
  await fireEvent.keyDown(surface, { key: "ArrowRight" });
  expect(view.getByText("x 1501 · y 500 px")).toBeInTheDocument();
  await fireEvent.keyDown(surface, { key: "Enter" });
  expect(getImageData).toHaveBeenLastCalledWith(1501, 500, 1, 1);
  expect(onSignalSample).toHaveBeenCalledWith(7, [18, 52, 86], null);
});

test("letterboxing is ignored and a scaled preview maps to the original pixel grid", async () => {
  sourceWidth = 1000;
  sourceHeight = 1000;
  decodedWidth = 1000;
  decodedHeight = 1000;
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);

  await fireEvent.mouseMove(surface, { clientX: 50, clientY: 250 });
  await fireEvent.click(surface, { clientX: 50, clientY: 250 });
  // Only the one-off full-frame read for the live aids may have happened.
  expect(getImageData).not.toHaveBeenCalledWith(expect.anything(), expect.anything(), 1, 1);
  expect(onSignalSample).not.toHaveBeenCalled();

  await fireEvent.mouseMove(surface, { clientX: 500, clientY: 250 });
  await fireEvent.click(surface, { clientX: 500, clientY: 250 });
  expect(getImageData).toHaveBeenCalledWith(500, 500, 1, 1);
  expect(onSignalSample).toHaveBeenCalledWith(7, [18, 52, 86], null);

  // A pointer move into the letterbox must not erase the last usable pixel.
  await fireEvent.mouseMove(surface, { clientX: 50, clientY: 250 });
  await fireEvent.keyDown(surface, { key: "ArrowRight" });
  expect(view.getByText("x 501 · y 500 px")).toBeInTheDocument();
  await fireEvent.keyDown(surface, { key: "Enter" });
  expect(getImageData).toHaveBeenLastCalledWith(501, 500, 1, 1);
});

test("keyboard arrows select an exact pixel and Enter samples it", async () => {
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);

  await fireEvent.keyDown(surface, { key: "ArrowRight" });
  await fireEvent.keyDown(surface, { key: "ArrowDown" });
  await fireEvent.keyDown(surface, { key: "Enter" });
  expect(getImageData).toHaveBeenCalledWith(1001, 501, 1, 1);
  expect(onSignalSample).toHaveBeenCalledWith(7, [18, 52, 86], null);

  await fireEvent.keyDown(surface, { key: "Home" });
  expect(view.getByText("x 0 · y 501 px")).toBeInTheDocument();
  await fireEvent.keyDown(surface, { key: "End" });
  expect(view.getByText("x 1999 · y 501 px")).toBeInTheDocument();
  await fireEvent.keyDown(surface, { key: " " });
  expect(getImageData).toHaveBeenLastCalledWith(1999, 501, 1, 1);
});

test("Escape cancels from the keyboard even when focus is elsewhere", async () => {
  const onCancel = vi.fn();
  const view = renderSampling(vi.fn(), onCancel);
  await waitUntilReady(view);
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(onCancel).toHaveBeenCalledOnce();
  await fireEvent.keyDown(window, { key: "Enter" });
  expect(onCancel).toHaveBeenCalledOnce();
});

test("a decode failure is visible and cancellable instead of sampling a guess", async () => {
  failDecode = true;
  const onSignalSample = vi.fn();
  const onCancel = vi.fn();
  const view = renderSampling(onSignalSample, onCancel);
  expect(await view.findByRole("alert")).toHaveTextContent(/Nie udało się odczytać zrzutu/);
  expect(getImageData).not.toHaveBeenCalled();
  const surface = view.getByRole("button", {
    name: "Pobieranie koloru ze zrzutu: Kolor 1",
  });
  await fireEvent.click(surface, { clientX: 500, clientY: 250 });
  expect(onSignalSample).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole("button", { name: "Anuluj (Esc)" }));
  expect(onCancel).toHaveBeenCalledOnce();
});

test("a frame whose decoded size disagrees with editor state is rejected", async () => {
  sourceWidth = 2000;
  sourceHeight = 1000;
  decodedWidth = 1920;
  decodedHeight = 1080;
  const view = renderSampling();
  expect(await view.findByRole("alert")).toHaveTextContent(/Wymiary zrzutu nie zgadzają się/);
  expect(getImageData).not.toHaveBeenCalled();
});

test("a pending decode finishing after unmount cannot publish a sample", async () => {
  pendingLoad = null;
  const onSignalSample = vi.fn();
  const view = render(Canvas, {
    imageBase64: "source",
    imageWidth: sourceWidth,
    imageHeight: sourceHeight,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: { before: "before", after: "after" },
    mode: "preprocessing",
    onRoiRectChange: vi.fn(),
    sampling: target(),
    onSignalSample,
    onCancelSignalSampling: vi.fn(),
  });
  const surface = view.getByRole("button", {
    name: "Pobieranie koloru ze zrzutu: Kolor 1",
  });
  cleanup();
  finishPendingLoad();
  await tick();
  await fireEvent.click(surface, { clientX: 500, clientY: 250 });
  expect(onSignalSample).not.toHaveBeenCalled();
  expect(getImageData).not.toHaveBeenCalled();
});

/**
 * A small 20×10 frame (fitted 1:1 to the 1000×500 mock container at 50×)
 * whose pixel (10, 5) — the start cursor — is distinct from the background.
 * `getImageData` returns real slices so the live aids have data to show.
 */
function useRealFrame() {
  sourceWidth = 20;
  sourceHeight = 10;
  decodedWidth = 20;
  decodedHeight = 10;
  const pixels = new Uint8ClampedArray(20 * 10 * 4);
  for (let i = 0; i < 200; i++) pixels.set([10, 20, 30, 255], i * 4);
  pixels.set([200, 100, 50, 255], (5 * 20 + 10) * 4);
  getImageData = vi.fn((x: number, y: number, w: number, h: number) => {
    const data = new Uint8ClampedArray(w * h * 4);
    for (let row = 0; row < h; row++) {
      const start = ((y + row) * 20 + x) * 4;
      data.set(pixels.subarray(start, start + w * 4), row * w * 4);
    }
    return { data };
  });
  const putImageData = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    drawImage,
    getImageData,
    createImageData: (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) }),
    putImageData,
  } as never);
  return { putImageData };
}

test("the live readout and loupe show the colour under the cursor beside the current one", async () => {
  useRealFrame();
  const view = renderSampling();
  await waitUntilReady(view);
  expect(view.getByTestId("sampler-hover-color")).toHaveTextContent("200/100/50");
  expect(view.getByTestId("sampler-current-color")).toHaveTextContent("255/255/255");
  const loupe = view.getByTestId("sampler-loupe");
  expect(loupe).toHaveTextContent("200/100/50");

  const surface = view.getByRole("button", { name: "Pobieranie koloru ze zrzutu: Kolor 1" });
  await fireEvent.keyDown(surface, { key: "ArrowRight" });
  expect(view.getByTestId("sampler-hover-color")).toHaveTextContent("10/20/30");
});

test("a 3x3 sample reads the square around the cursor and writes its median", async () => {
  useRealFrame();
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);
  await fireEvent.click(view.getByRole("button", { name: "3×3" }));
  expect(view.getByRole("button", { name: "3×3" })).toHaveAttribute("aria-pressed", "true");
  expect(surface).toHaveFocus();
  // The odd pixel is outvoted by its eight neighbours.
  expect(view.getByTestId("sampler-hover-color")).toHaveTextContent("10/20/30");
  await fireEvent.keyDown(surface, { key: "Enter" });
  expect(getImageData).toHaveBeenLastCalledWith(9, 4, 3, 3);
  expect(onSignalSample).toHaveBeenCalledWith(7, [10, 20, 30], null);
  // Restore the default for the other tests (the size is remembered per page).
  await fireEvent.click(view.getByRole("button", { name: "1 px" }));
});

test("Shift adds points and the final pick writes their median with a covering tolerance", async () => {
  useRealFrame();
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);

  await fireEvent.keyDown(surface, { key: "Enter", shiftKey: true });
  expect(onSignalSample).not.toHaveBeenCalled();
  expect(view.getByTestId("sampler-points")).toHaveTextContent("Punkty (1)");
  await fireEvent.keyDown(surface, { key: "ArrowRight" });
  await fireEvent.click(surface, { clientX: 525, clientY: 275, shiftKey: true });
  expect(view.getByTestId("sampler-points")).toHaveTextContent("Punkty (2)");
  await fireEvent.keyDown(surface, { key: "Backspace" });
  expect(view.getByTestId("sampler-points")).toHaveTextContent("Punkty (1)");

  // Plain Enter on another pixel joins the set and writes it.
  await fireEvent.keyDown(surface, { key: "Enter" });
  expect(onSignalSample).toHaveBeenCalledWith(7, [10, 20, 30], { tolerance: 192 });
});

test("pending points can be applied or cleared from the banner", async () => {
  useRealFrame();
  const onSignalSample = vi.fn();
  const view = renderSampling(onSignalSample);
  const surface = await waitUntilReady(view);
  await fireEvent.keyDown(surface, { key: " ", shiftKey: true });
  await fireEvent.click(view.getByRole("button", { name: "Wyczyść" }));
  expect(view.queryByTestId("sampler-points")).toBeNull();

  await fireEvent.keyDown(surface, { key: "Enter", shiftKey: true });
  await fireEvent.click(view.getByRole("button", { name: "Zastosuj punkty" }));
  expect(onSignalSample).toHaveBeenCalledWith(7, [200, 100, 50], null);
});

test("the match highlight is limited to the ROI and reports its share", async () => {
  const { putImageData } = useRealFrame();
  const view = renderSampling();
  await waitUntilReady(view);
  expect(view.getByTestId("sampler-match-overlay")).toHaveAttribute("width", "12");
  // ROI (0.1, 0.2, 0.6, 0.5) of 20×10 is 12×5 = 60 px; one of them matches.
  await waitFor(() =>
    expect(view.getByText("pasuje 1,7% obszaru · tolerancja 16")).toBeInTheDocument(),
  );
  expect(putImageData).toHaveBeenCalled();

  await fireEvent.click(view.getByRole("button", { name: "Podświetl dopasowanie" }));
  expect(view.queryByTestId("sampler-match-overlay")).toBeNull();
  expect(view.queryByText(/pasuje/)).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Podświetl dopasowanie" }));
});

test("adjusting a tolerance highlights its matches on the frame without sampling", async () => {
  useRealFrame();
  const view = render(Canvas, {
    imageBase64: "source",
    imageWidth: sourceWidth,
    imageHeight: sourceHeight,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: null,
    mode: "roi",
    onRoiRectChange: vi.fn(),
    matchPreview: { roiIdx: 0, signal: { color: [10, 20, 30], tolerance: 0 } },
  });
  expect(await view.findByTestId("tolerance-match-overlay")).toHaveAttribute("width", "12");
  // 59 of the ROI's 60 px are the background colour.
  await waitFor(() =>
    expect(view.getByRole("status")).toHaveTextContent("pasuje 98,3% obszaru · tolerancja 0"),
  );

  await view.rerender({
    matchPreview: { roiIdx: 0, signal: { color: [200, 100, 50], tolerance: 5 } },
  });
  await waitFor(() =>
    expect(view.getByRole("status")).toHaveTextContent("pasuje 1,7% obszaru · tolerancja 5"),
  );

  // Another ROI's preview, or none, shows nothing.
  await view.rerender({
    matchPreview: { roiIdx: 3, signal: { color: [10, 20, 30], tolerance: 0 } },
  });
  expect(view.queryByTestId("tolerance-match-overlay")).toBeNull();
  await view.rerender({ matchPreview: null });
  expect(view.queryByTestId("tolerance-match-overlay")).toBeNull();
  expect(view.queryByRole("status")).toBeNull();
});

test("the full mask paints every signal on the frame and yields to a tolerance highlight", async () => {
  useRealFrame();
  const mask = {
    signals: [{ color: [10, 20, 30] as [number, number, number], tolerance: 0 }],
    combinator: "any" as const,
    min_signal_pixels: 1,
  };
  const view = render(Canvas, {
    imageBase64: "source",
    imageWidth: sourceWidth,
    imageHeight: sourceHeight,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: null,
    mode: "roi",
    onRoiRectChange: vi.fn(),
    signalMask: mask,
  });
  expect(await view.findByTestId("signal-mask-overlay")).toHaveAttribute("width", "12");
  await waitFor(() =>
    expect(view.getByRole("status")).toHaveTextContent(
      "Maska: pasuje 98,3% obszaru · zrzut przechodzi",
    ),
  );

  // Excluding the background leaves no match: the frame is rejected.
  await view.rerender({
    signalMask: { ...mask, exclude: [{ color: [10, 20, 30], tolerance: 0 }] },
  });
  await waitFor(() =>
    expect(view.getByRole("status")).toHaveTextContent(
      "Maska: pasuje 0% obszaru · zrzut pominięty",
    ),
  );

  await view.rerender({
    matchPreview: { roiIdx: 0, signal: { color: [10, 20, 30], tolerance: 0 } },
  });
  expect(view.queryByTestId("signal-mask-overlay")).toBeNull();
  expect(view.getByTestId("tolerance-match-overlay")).toBeInTheDocument();
  await view.rerender({ matchPreview: null, signalMask: null });
  expect(view.queryByTestId("signal-mask-overlay")).toBeNull();
});

test("an undecodable frame simply shows no tolerance highlight", async () => {
  failDecode = true;
  const view = render(Canvas, {
    imageBase64: "source",
    imageWidth: sourceWidth,
    imageHeight: sourceHeight,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: null,
    mode: "roi",
    onRoiRectChange: vi.fn(),
    matchPreview: { roiIdx: 0, signal: { color: [10, 20, 30], tolerance: 0 } },
  });
  await tick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(view.queryByTestId("tolerance-match-overlay")).toBeNull();
});
