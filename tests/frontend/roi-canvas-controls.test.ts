import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Overlay from "#lib/components/preset-editor/roi-overlay.svelte";
import Compare from "#lib/components/preset-editor/before-after-slider.svelte";
import { blankEditorRoi, toPreset } from "#lib/components/preset-editor/editor-roi.ts";
import { anchoredGeometry } from "#lib/components/preset-editor/roi-geometry.ts";
const rect = { x: 0.2, y: 0.2, width: 0.4, height: 0.4 };
const fit = { left: 0, top: 0, width: 1000, height: 500 };
beforeEach(() => vi.useFakeTimers());
function setup() {
  const containerEl = document.createElement("div");
  vi.spyOn(containerEl, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 1000, 500));
  const onRoiRectChange = vi.fn();
  const roi = toPreset(blankEditorRoi("subtitles", rect));
  return {
    containerEl,
    onRoiRectChange,
    rois: [roi],
    fit,
    containerW: 1000,
    containerH: 500,
    frameWidth: 1000,
    frameHeight: 500,
    activeRoiIdx: 0,
  };
}
test("drawing commits one normalized ROI, handles reverse drag, and ignores zero-size clicks", async () => {
  const props = setup();
  const view = render(Overlay, props);
  const area = view.getByRole("presentation");
  await fireEvent.pointerDown(area, { clientX: 800, clientY: 400 });
  await fireEvent.pointerMove(area, { clientX: 100, clientY: 50 });
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
  await fireEvent.pointerUp(area);
  await vi.advanceTimersByTimeAsync(20);
  expect(props.onRoiRectChange).toHaveBeenCalledWith(0, {
    x: 0.1,
    y: 0.1,
    width: 0.7000000000000001,
    height: 0.7000000000000001,
  });
  props.onRoiRectChange.mockClear();
  await fireEvent.pointerDown(area, { clientX: 300, clientY: 200 });
  await fireEvent.pointerUp(area);
  await vi.advanceTimersByTimeAsync(20);
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
  // A click with a small slip must not shrink the area to a speck.
  await fireEvent.pointerDown(area, { clientX: 800, clientY: 200 });
  await fireEvent.pointerMove(area, { clientX: 803, clientY: 240 });
  await fireEvent.pointerUp(area);
  await vi.advanceTimersByTimeAsync(20);
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
});

test("a drag inside an area moves it, unless the area is still a placeholder", async () => {
  const props = setup();
  const view = render(Overlay, props);
  const area = view.getByRole("presentation");
  const drag = async (to: { clientX: number; clientY: number }) => {
    await fireEvent.pointerDown(area, { clientX: 300, clientY: 200 });
    await fireEvent.pointerMove(window, to);
    await vi.advanceTimersByTimeAsync(20);
    await fireEvent.pointerUp(window);
    await vi.advanceTimersByTimeAsync(20);
  };
  await drag({ clientX: 302, clientY: 201 });
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
  await drag({ clientX: 400, clientY: 250 });
  const moved = props.onRoiRectChange.mock.lastCall![1];
  expect(moved.x).toBeCloseTo(0.3);
  expect(moved.y).toBeCloseTo(0.3);
  expect(moved).toMatchObject({ width: 0.4, height: 0.4 });

  await view.rerender({ drawInside: true });
  await drag({ clientX: 500, clientY: 250 });
  const drawn = props.onRoiRectChange.mock.lastCall![1];
  expect(drawn.x).toBeCloseTo(0.3);
  expect(drawn.width).toBeCloseTo(0.2);
  expect(drawn.height).toBeCloseTo(0.1);
});

test("areas are selected on the screenshot, also one inside another", async () => {
  const props = setup();
  const onSelectRoi = vi.fn();
  const named = (name: string, r: typeof rect) => toPreset(blankEditorRoi(name, r));
  const rois = [
    named("duży", rect),
    named("mały", { x: 0.3, y: 0.3, width: 0.1, height: 0.1 }),
    named("obok", { x: 0.8, y: 0.8, width: 0.1, height: 0.1 }),
  ];
  const view = render(Overlay, { ...props, rois, onSelectRoi });
  expect(view.getByText("mały")).toBeInTheDocument();
  const area = view.getByRole("presentation");
  const press = (clientX: number, clientY: number) =>
    fireEvent.pointerDown(area, { clientX, clientY });

  // A click reaches the inner area; a drag from the same place moves the active one.
  await press(350, 175);
  expect(onSelectRoi).not.toHaveBeenCalled();
  await fireEvent.pointerUp(window);
  expect(onSelectRoi).toHaveBeenLastCalledWith(1);
  onSelectRoi.mockClear();
  await press(350, 175);
  await fireEvent.pointerMove(window, { clientX: 400, clientY: 175 });
  await fireEvent.pointerUp(window);
  await vi.advanceTimersByTimeAsync(20);
  expect(onSelectRoi).not.toHaveBeenCalled();
  expect(props.onRoiRectChange.mock.lastCall![0]).toBe(0);

  // Another area is selected and moved in one gesture.
  await press(850, 425);
  expect(onSelectRoi).toHaveBeenLastCalledWith(2);
  await fireEvent.pointerMove(window, { clientX: 800, clientY: 425 });
  await fireEvent.pointerUp(window);
  await vi.advanceTimersByTimeAsync(20);
  expect(props.onRoiRectChange.mock.lastCall![0]).toBe(2);
});

test("mapped ROIs and enabled center bands follow frame dimensions; missing geometry or fit stays safe", async () => {
  const props = setup();
  const mapped = {
    ...props.rois[0],
    geometry: anchoredGeometry({ width: 500, height: 250 }, "bottom_center"),
    center_line_filter: {
      bands: [
        { start_ratio: 0.2, width_ratio: 0.4, enabled: true },
        { start_ratio: 0.7, width_ratio: 0.1, enabled: false },
      ],
    },
  };
  const view = render(Overlay, {
    ...props,
    rois: [mapped, { ...props.rois[0], geometry: undefined }],
  });
  expect(view.container.querySelectorAll(".border-2.border-dashed")).toHaveLength(1);
  expect(view.container.querySelectorAll(".border-x")).toHaveLength(1);
  const area = view.getByRole("presentation");
  await fireEvent.pointerMove(area);
  await fireEvent.pointerUp(area);
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
  await fireEvent.pointerDown(view.getByRole("button", { name: "Róg ramki: prawy dolny" }), {
    clientX: 600,
    clientY: 300,
  });
  await fireEvent.pointerMove(window, { clientX: 800, clientY: 400 });
  await fireEvent.pointerMove(window, { clientX: 900, clientY: 450 });
  await vi.advanceTimersByTimeAsync(20);
  expect(props.onRoiRectChange).toHaveBeenCalledOnce();
  await fireEvent.pointerUp(window);
  await view.rerender({ fit: null });
  await fireEvent.pointerDown(area);
  await fireEvent.pointerUp(area);
  expect(view.container.querySelector('[style="display: none;"]')).not.toBeNull();
  await view.rerender({ fit, containerEl: null });
  await fireEvent.pointerDown(area);
  await fireEvent.pointerUp(area);
  expect(props.onRoiRectChange).toHaveBeenCalledOnce();
  await view.rerender({ containerEl: props.containerEl, rois: [], activeRoiIdx: -1 });
  expect(view.queryAllByRole("button")).toHaveLength(0);
});
test.each(["lewy górny", "prawy górny", "lewy dolny", "prawy dolny"])(
  "corner %s resizes within frame bounds and stops listening after release",
  async (corner) => {
    const props = setup();
    const view = render(Overlay, props);
    await fireEvent.pointerDown(view.getByRole("button", { name: `Róg ramki: ${corner}` }), {
      clientX: 200,
      clientY: 100,
    });
    await fireEvent.pointerMove(window, { clientX: 900, clientY: 450 });
    await vi.advanceTimersByTimeAsync(20);
    const changed = props.onRoiRectChange.mock.calls[0][1];
    expect(changed.x).toBeGreaterThanOrEqual(0);
    expect(changed.x + changed.width).toBeCloseTo(0.9);
    expect(changed.y + changed.height).toBeCloseTo(0.9);
    await fireEvent.pointerUp(window);
    props.onRoiRectChange.mockClear();
    await fireEvent.pointerMove(window, { clientX: 0, clientY: 0 });
    await vi.advanceTimersByTimeAsync(20);
    expect(props.onRoiRectChange).not.toHaveBeenCalled();
  },
);
test("before/after comparison clamps split position and hides without an active ROI", async () => {
  const { containerEl } = setup();
  const view = render(Compare, {
    activeRect: rect,
    fit,
    beforePng: "before",
    afterPng: "after",
    containerEl,
  });
  const slider = view.getByRole("slider");
  expect(slider).toHaveAttribute("aria-valuenow", "50");
  await fireEvent.pointerDown(slider, { clientX: 250 });
  expect(slider).toHaveAttribute("aria-valuenow", "25");
  await fireEvent.pointerMove(window, { clientX: 2000 });
  expect(slider).toHaveAttribute("aria-valuenow", "100");
  await fireEvent.pointerMove(window, { clientX: -100 });
  expect(slider).toHaveAttribute("aria-valuenow", "0");
  await fireEvent.pointerUp(window);
  await fireEvent.pointerMove(window, { clientX: 500 });
  expect(slider).toHaveAttribute("aria-valuenow", "0");
  await view.rerender({ activeRect: null, fit: null });
  expect(view.queryByRole("slider")).not.toBeInTheDocument();
});

test("the frame can be moved by its grip and adjusted with the arrow keys", async () => {
  const props = setup();
  const rect = { x: 0.2, y: 0.2, width: 0.4, height: 0.4 };
  props.rois = [{ ...props.rois[0], rect, geometry: undefined }] as never;
  const view = render(Overlay, props);
  const last = () => props.onRoiRectChange.mock.lastCall?.[1];
  const grip = view.getByRole("button", { name: "Przesuń ramkę" });
  await fireEvent.pointerDown(grip, { clientX: 400, clientY: 100 });
  await fireEvent.pointerMove(window, { clientX: 2000, clientY: 150 });
  await vi.advanceTimersByTimeAsync(20);
  await fireEvent.pointerUp(window);
  expect(last().x).toBeCloseTo(0.6);
  expect(last().y).toBeCloseTo(0.3);
  expect(last()).toMatchObject({ width: 0.4, height: 0.4 });

  await fireEvent.keyDown(grip, { key: "ArrowLeft" });
  expect(last().x).toBeCloseTo(0.19);
  await fireEvent.keyDown(grip, { key: "ArrowDown", shiftKey: true });
  expect(last().y).toBeCloseTo(0.201);

  const corner = view.getByRole("button", { name: "Róg ramki: prawy dolny" });
  await fireEvent.keyDown(corner, { key: "ArrowRight" });
  expect(last().width).toBeCloseTo(0.41);
  expect(last().height).toBeCloseTo(0.4);
  await fireEvent.keyDown(view.getByRole("button", { name: "Róg ramki: lewy górny" }), {
    key: "ArrowUp",
  });
  expect(last().y).toBeCloseTo(0.19);
  expect(last().height).toBeCloseTo(0.41);

  // A corner stops before the opposite one.
  await view.rerender({ rois: [{ ...props.rois[0], rect: { ...rect, width: 0.01 } }] as never });
  await fireEvent.keyDown(corner, { key: "ArrowLeft" });
  expect(last().width).toBeCloseTo(0.01);
  props.onRoiRectChange.mockClear();
  await fireEvent.keyDown(corner, { key: "Tab" });
  await fireEvent.keyDown(grip, { key: "Tab" });
  expect(props.onRoiRectChange).not.toHaveBeenCalled();
});

test("the before/after divider follows the keyboard", async () => {
  const view = render(Compare, {
    activeRect: { x: 0, y: 0, width: 1, height: 1 },
    fit,
    beforePng: "a",
    afterPng: "b",
    containerEl: document.body,
  });
  const slider = view.getByRole("slider");
  await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(slider).toHaveAttribute("aria-valuenow", "55");
  await fireEvent.keyDown(slider, { key: "Home" });
  await fireEvent.keyDown(slider, { key: "ArrowLeft" });
  await fireEvent.keyDown(slider, { key: "a" });
  expect(slider).toHaveAttribute("aria-valuenow", "0");
  // Both pictures lie on the screenshot, not on the whole canvas.
  expect(view.getByAltText("Po")).toHaveStyle({ width: `${fit.width}px`, left: `${fit.left}px` });
});
