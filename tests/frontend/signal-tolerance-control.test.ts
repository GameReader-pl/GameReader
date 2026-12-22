import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import ToleranceControl from "$lib/components/preset-editor/signal-tolerance-control.svelte";

test("dragging updates the number, the range and the highlight before release", async () => {
  const onChange = vi.fn();
  const onPreview = vi.fn();
  const view = render(ToleranceControl, {
    color: [100, 100, 100],
    tolerance: 10,
    label: "Tolerancja koloru 1",
    onChange,
    onPreview,
  });
  const thumb = view.getByRole("slider", { name: "Suwak — Tolerancja koloru 1" });
  // The track sits beside the thumb; 255 px wide maps one pixel to one step.
  const track = thumb.previousElementSibling as HTMLElement;
  vi.spyOn(track, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 255, 5));
  const number = view.getByLabelText("Tolerancja koloru 1");

  await fireEvent.pointerDown(thumb, { clientX: 10 });
  await fireEvent.pointerMove(window, { clientX: 40 });
  expect(number).toHaveValue(40);
  expect(view.getByText("60/60/60 – 140/140/140")).toBeInTheDocument();
  expect(onPreview).toHaveBeenLastCalledWith({ color: [100, 100, 100], tolerance: 40 });
  expect(onChange).not.toHaveBeenCalled();

  await fireEvent.pointerUp(window);
  expect(onChange).toHaveBeenCalledExactlyOnceWith(40);
});

test("the simple view pairs the number with a slider that still reaches wide tolerances", async () => {
  const onChange = vi.fn();
  const props = { color: [200, 200, 200], label: "Tolerancja koloru 1", view: "simple" as const };
  const view = render(ToleranceControl, { ...props, tolerance: 16, onChange });
  const slider = view.getByRole("slider", { name: "Suwak — Tolerancja koloru 1" });
  expect(slider).toHaveAttribute("aria-valuemax", "128");
  expect(view.getByLabelText("Tolerancja koloru 1")).toHaveValue(16);
  await fireEvent.keyDown(slider, { key: "ArrowRight" });
  expect(onChange).toHaveBeenLastCalledWith(17);
  await view.rerender({ ...props, tolerance: 200, onChange });
  expect(slider).toHaveAttribute("aria-valuemax", "255");
});
