import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Slider from "$lib/components/ui/slider/slider.svelte";

test("release mode renders previews and persists exactly once on release", async () => {
  const onValueInput = vi.fn();
  const onValueChange = vi.fn();
  const view = render(Slider, {
    value: 10,
    commitOnRelease: true,
    onValueInput,
    onValueChange,
    ariaLabel: "Volume",
  });
  vi.spyOn(view.getByRole("presentation"), "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 100, 5),
  );
  const thumb = view.getByRole("slider", { name: "Volume" });
  await fireEvent.pointerDown(thumb, { clientX: 20 });
  await fireEvent.pointerMove(window, { clientX: 65 });
  expect(thumb).toHaveAttribute("aria-valuenow", "65");
  expect(onValueInput.mock.calls).toEqual([[20], [65]]);
  expect(onValueChange).not.toHaveBeenCalled();
  await fireEvent.pointerUp(window);
  await fireEvent.pointerUp(window);
  expect(onValueChange.mock.calls).toEqual([[65]]);
});

test.each([
  ["ArrowRight", 11],
  ["ArrowUp", 11],
  ["ArrowLeft", 9],
  ["ArrowDown", 9],
  ["PageUp", 20],
  ["PageDown", 0],
  ["Home", 0],
  ["End", 100],
  ["Escape", 10],
])("keyboard %s updates the accessible value to %s", async (key, expected) => {
  const view = render(Slider, { defaultValue: 10, commitOnRelease: true });
  const thumb = view.getByRole("slider");
  await fireEvent.keyDown(thumb, { key });
  expect(thumb).toHaveAttribute("aria-valuenow", String(expected));
});

test("track clicks snap to the step and commit immediately", async () => {
  const onValueChange = vi.fn();
  const view = render(Slider, { min: 0, max: 1, step: 0.1, commitOnRelease: true, onValueChange });
  const track = view.getByRole("presentation");
  vi.spyOn(track, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 100, 5));
  await fireEvent.click(track, { clientX: 34 });
  expect(onValueChange).toHaveBeenLastCalledWith(0.3);
  await fireEvent.click(track, { clientX: 150 });
  expect(onValueChange).toHaveBeenLastCalledWith(1);
});

test("continuous sliders publish while dragging and ignore moves after cancellation", async () => {
  const onValueChange = vi.fn();
  const view = render(Slider, { onValueChange });
  vi.spyOn(view.getByRole("presentation"), "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 100, 5),
  );
  await fireEvent.pointerDown(view.getByRole("slider"), { clientX: 20 });
  await fireEvent.pointerMove(window, { clientX: 65 });
  await fireEvent.pointerCancel(window);
  await fireEvent.pointerMove(window, { clientX: 80 });
  expect(onValueChange.mock.calls).toEqual([[20], [65]]);
});

test("range sliders sort crossed thumbs and ignore track clicks", async () => {
  const onValueChange = vi.fn();
  const view = render(Slider, { type: "range", defaultValue: [20, 80], onValueChange });
  const track = view.getByRole("presentation");
  vi.spyOn(track, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 100, 5));
  await fireEvent.click(track, { clientX: 50 });
  expect(onValueChange).not.toHaveBeenCalled();
  await fireEvent.pointerDown(view.getByRole("slider", { name: "min" }), { clientX: 90 });
  await fireEvent.pointerUp(window);
  expect(onValueChange).toHaveBeenLastCalledWith([80, 90]);
  await fireEvent.keyDown(view.getByRole("slider", { name: "max" }), { key: "End" });
  expect(onValueChange).toHaveBeenLastCalledWith([80, 100]);
  await fireEvent.keyDown(view.getByRole("slider", { name: "min" }), { key: "Home" });
  expect(onValueChange).toHaveBeenLastCalledWith([0, 100]);
  await fireEvent.keyDown(view.getByRole("slider", { name: "min" }), { key: "ArrowRight" });
  expect(onValueChange).toHaveBeenLastCalledWith([1, 100]);
});

test("zero-width tracks do not generate invalid values", async () => {
  const onValueChange = vi.fn();
  const view = render(Slider, { value: 30, onValueChange });
  await fireEvent.pointerDown(view.getByRole("slider"), { clientX: 50 });
  await fireEvent.pointerUp(window);
  expect(onValueChange).not.toHaveBeenCalled();
  expect(view.getByRole("slider")).toHaveAttribute("aria-valuenow", "30");
});

test("Shift drags a wide range one step per pointer pixel and leaves without a jump", async () => {
  // A 1206 px wide area on a 370 px track: a plain drag moves ~3.26 px per pointer pixel.
  const onValueChange = vi.fn();
  const view = render(Slider, {
    type: "range",
    min: 0,
    max: 1206,
    defaultValue: [300, 900],
    thumbLabels: ["Lewa", "Prawa"],
    onValueChange,
  });
  vi.spyOn(view.getByRole("presentation"), "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 370, 5),
  );
  const left = view.getByRole("slider", { name: "Lewa" });

  // Negative control: without Shift one pointer pixel cannot reach the neighbouring value.
  await fireEvent.pointerDown(left, { clientX: 100 });
  const coarseStart = Number(left.getAttribute("aria-valuenow"));
  await fireEvent.pointerMove(window, { clientX: 101 });
  expect(Number(left.getAttribute("aria-valuenow")) - coarseStart).toBeGreaterThan(1);

  // Fine mode: every pointer pixel is exactly one value step, from where the thumb is.
  const fineStart = Number(left.getAttribute("aria-valuenow"));
  await fireEvent.pointerMove(window, { clientX: 101, shiftKey: true });
  expect(left).toHaveAttribute("aria-valuenow", String(fineStart));
  for (let dx = 1; dx <= 5; dx++) {
    await fireEvent.pointerMove(window, { clientX: 101 + dx, shiftKey: true });
    expect(left).toHaveAttribute("aria-valuenow", String(fineStart + dx));
  }
  await fireEvent.pointerMove(window, { clientX: 104, shiftKey: true });
  expect(left).toHaveAttribute("aria-valuenow", String(fineStart + 3));

  // Releasing Shift continues from the thumb instead of snapping it under the pointer.
  await fireEvent.pointerMove(window, { clientX: 104 });
  expect(left).toHaveAttribute("aria-valuenow", String(fineStart + 3));
  await fireEvent.pointerUp(window);
  expect(onValueChange).toHaveBeenLastCalledWith([fineStart + 3, 900]);

  // A new grab starts from the pointer again (the offset does not leak between drags).
  await fireEvent.pointerDown(left, { clientX: 37 });
  expect(left).toHaveAttribute("aria-valuenow", "121");
});
