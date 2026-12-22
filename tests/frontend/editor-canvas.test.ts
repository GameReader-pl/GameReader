import { beforeEach, afterEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Canvas from "#lib/components/preset-editor/roi-canvas.svelte";
import { CanvasZoom, MAX_ZOOM } from "#lib/components/preset-editor/canvas-zoom.svelte.ts";
import { blankEditorRoi, toPreset } from "#lib/components/preset-editor/editor-roi.ts";
// The canvas keeps 10 px around the image for corner handles, so this box puts
// the image at exactly 0,0 with 1000×500 px.
beforeEach(() => {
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
});
afterEach(() => vi.unstubAllGlobals());

test("canvas switches from empty to ROI editing to before/after comparison without changing source", async () => {
  const onRoiRectChange = vi.fn();
  const roi = toPreset(blankEditorRoi("Subtitle", { x: 0.1, y: 0.2, width: 0.6, height: 0.5 }));
  const view = render(Canvas, {
    imageBase64: null,
    imageWidth: 0,
    imageHeight: 0,
    rois: [roi],
    activeRoiIdx: 0,
    beforeAfter: null,
    mode: "roi",
    onRoiRectChange,
  });
  expect(view.getByText("Brak obrazu")).toBeInTheDocument();
  await view.rerender({ imageBase64: "source", imageWidth: 1000, imageHeight: 500 });
  expect(await view.findByRole("img", { name: "Podgląd" })).toHaveAttribute(
    "src",
    "data:image/png;base64,source",
  );
  expect(view.getAllByRole("button", { name: /Róg ramki/ })).toHaveLength(4);
  const area = view.getAllByRole("presentation")[1];
  await fireEvent.pointerDown(area, { clientX: 100, clientY: 100 });
  await fireEvent.pointerMove(area, { clientX: 400, clientY: 300 });
  await fireEvent.pointerUp(area);
  await waitFor(() =>
    expect(onRoiRectChange).toHaveBeenCalledWith(0, {
      x: 0.1,
      y: 0.2,
      width: 0.30000000000000004,
      height: 0.39999999999999997,
    }),
  );
  await view.rerender({ mode: "preprocessing", beforeAfter: { before: "before", after: "after" } });
  expect(view.queryAllByRole("button", { name: /Róg ramki/ })).toHaveLength(0);
  expect(view.getByRole("slider")).toHaveAttribute("aria-valuenow", "50");
  expect(view.getByRole("img", { name: "Podgląd" })).toHaveAttribute(
    "src",
    "data:image/png;base64,source",
  );
  await view.rerender({ activeRoiIdx: -1 });
  expect(view.queryByRole("slider")).toBeNull();
  await view.rerender({ beforeAfter: null });
  expect(view.queryByRole("slider")).toBeNull();
});

test("the screenshot zooms to the pointer, pans and shows the area up close", async () => {
  const zoom = new CanvasZoom();
  // Nothing is measured yet, so there is nothing to move.
  zoom.showRect({ x: 0, y: 0, width: 1, height: 1 });
  zoom.zoomAt({ x: 0, y: 0 }, 2);
  zoom.pan(10, 10);
  expect(zoom.zoom).toBe(1);

  const view = render(Canvas, {
    imageBase64: "source",
    imageWidth: 1000,
    imageHeight: 500,
    rois: [],
    activeRoiIdx: -1,
    beforeAfter: null,
    mode: "roi",
    onRoiRectChange: vi.fn(),
    zoom,
  });
  const image = await view.findByRole("img", { name: "Podgląd" });
  const left = () => parseFloat(image.style.left);
  const width = () => parseFloat(image.style.width);
  const canvas = image.parentElement!;
  expect([left(), width()]).toEqual([10, 1000]);

  // At the normal size the wheel belongs to the page.
  expect(await fireEvent.wheel(canvas, { deltaY: 100 })).toBe(true);
  expect(left()).toBe(10);

  const at = (left: number, width: number) => (260 - left) / width;
  const before = at(left(), width());
  const ctrl = { clientX: 250, clientY: 250, deltaY: -300, ctrlKey: true };
  expect(await fireEvent.wheel(canvas, ctrl)).toBe(false);
  expect(zoom.zoom).toBeGreaterThan(1.5);
  expect(at(left(), width())).toBeCloseTo(before);

  let from = left();
  await fireEvent.wheel(canvas, { deltaY: 40, shiftKey: true });
  expect(left()).toBeCloseTo(from - 40);
  from = left();
  await fireEvent.pointerDown(canvas, { button: 1, clientX: 100, clientY: 100 });
  await fireEvent.pointerMove(window, { clientX: 70, clientY: 100 });
  await fireEvent.pointerUp(window);
  await fireEvent.pointerMove(window, { clientX: 0, clientY: 0 });
  expect(left()).toBeCloseTo(from - 30);

  // The picture stops at its edge and answers at once on the way back.
  await fireEvent.wheel(canvas, { deltaX: -5000 });
  expect(left()).toBe(10);
  await fireEvent.wheel(canvas, { deltaX: 25 });
  expect(left()).toBeCloseTo(-15);

  zoom.showRect({ x: 0.4, y: 0.4, width: 0.2, height: 0.2 });
  await waitFor(() => expect(left() + width() / 2).toBeCloseTo(510));
  expect(zoom.zoom).toBeGreaterThan(4);
  expect(image.style.imageRendering).toBe("pixelated");
  for (let i = 0; i < 9; i++) zoom.in();
  expect(zoom.zoom).toBe(MAX_ZOOM);
  zoom.out();
  expect(zoom.zoom).toBeLessThan(MAX_ZOOM);
  zoom.reset();
  await waitFor(() => expect([left(), width()]).toEqual([10, 1000]));
});
