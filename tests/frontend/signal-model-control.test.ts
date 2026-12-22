import { expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import ModelControl from "#lib/components/preset-editor/signal-model-control.svelte";
import type { SubtitleSignal } from "#lib/bindings.ts";

const red: SubtitleSignal = { color: [204, 73, 47], tolerance: 10 };

function renderControl(signal: SubtitleSignal, extra: Record<string, unknown> = {}) {
  const onChange = vi.fn();
  const onPreview = vi.fn();
  const view = render(ModelControl, {
    signal,
    name: "koloru 1",
    number: 1,
    showOutline: true,
    onChange,
    onPreview,
    ...extra,
  });
  return { view, onChange, onPreview };
}

test("switching to R/G/B seeds every channel from the shared tolerance", async () => {
  const { view, onChange } = renderControl(red);
  expect(view.getByRole("button", { name: "Razem" })).toHaveAttribute("aria-pressed", "true");
  await fireEvent.click(view.getByRole("button", { name: "R/G/B" }));
  expect(onChange).toHaveBeenCalledExactlyOnceWith({ ...red, tolerance_rgb: [10, 10, 10] });
});

test("dragging a channel shows the value and the highlight before release", async () => {
  const signal = { ...red, tolerance_rgb: [10, 10, 10] as [number, number, number] };
  const { view, onChange, onPreview } = renderControl(signal);
  const thumb = view.getByRole("slider", { name: "Suwak — Tolerancja G koloru 1" });
  const track = thumb.previousElementSibling as HTMLElement;
  vi.spyOn(track, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 255, 5));

  await fireEvent.pointerDown(thumb, { clientX: 10 });
  await fireEvent.pointerMove(window, { clientX: 40 });
  expect(view.getByLabelText("Tolerancja G koloru 1")).toHaveValue(40);
  expect(onPreview).toHaveBeenLastCalledWith({ ...signal, tolerance_rgb: [10, 40, 10] });
  expect(onChange).not.toHaveBeenCalled();

  await fireEvent.pointerUp(window);
  // The legacy tolerance follows the widest channel for older apps.
  expect(onChange).toHaveBeenCalledExactlyOnceWith({
    ...signal,
    tolerance: 40,
    tolerance_rgb: [10, 40, 10],
  });
});

test("HSV edits keep the legacy tolerance wide and warn on a grey target", async () => {
  const hsv = { ...red, hsv: { hue: 8, saturation: 50, value: 60 } };
  const { view, onChange } = renderControl(hsv);
  expect(view.queryByText(/Prawie szary/)).toBeNull();
  await fireEvent.input(view.getByLabelText("Tolerancja odcienia koloru 1"), {
    target: { value: "20" },
  });
  const next = onChange.mock.calls[0][0] as SubtitleSignal;
  expect(next.hsv).toEqual({ hue: 20, saturation: 50, value: 60 });
  expect(next.tolerance).toBeGreaterThan(60);

  const grey = renderControl({ ...hsv, color: [250, 250, 250] });
  expect(grey.view.getByText(/Prawie szary/)).toBeInTheDocument();
});

test("lists without HSV offer only the shared and per-channel models", () => {
  const { view } = renderControl(red, { models: ["cube", "rgb"], showOutline: false });
  expect(view.queryByRole("button", { name: "HSV" })).toBeNull();
  expect(view.queryByRole("switch", { name: /obrysu/ })).toBeNull();
});

test("the outline rule is switched on, tuned and switched off per signal", async () => {
  const { view, onChange } = renderControl(red);
  await fireEvent.click(view.getByRole("switch", { name: "Wymagaj obrysu koloru 1" }));
  expect(onChange).toHaveBeenLastCalledWith({
    ...red,
    outline: { color: null, tolerance: 0, min_contrast: 80, radius: 1 },
  });
  view.unmount();

  const outlined: SubtitleSignal = {
    ...red,
    outline: { color: null, tolerance: 0, min_contrast: 80, radius: 1 },
  };
  const tuned = renderControl(outlined);
  await fireEvent.click(tuned.view.getByRole("button", { name: "2 px" }));
  expect(tuned.onChange).toHaveBeenLastCalledWith({
    ...outlined,
    outline: { ...outlined.outline, radius: 2 },
  });
  await fireEvent.click(tuned.view.getByRole("button", { name: "Kolor" }));
  expect(tuned.onChange).toHaveBeenLastCalledWith({
    ...outlined,
    outline: { ...outlined.outline, color: [0, 0, 0] },
  });
  await fireEvent.input(tuned.view.getByLabelText("Minimalny kontrast obrysu koloru 1"), {
    target: { value: "120" },
  });
  expect(tuned.onChange).toHaveBeenLastCalledWith({
    ...outlined,
    outline: { ...outlined.outline, min_contrast: 120 },
  });
  await fireEvent.click(tuned.view.getByRole("switch", { name: "Wymagaj obrysu koloru 1" }));
  // Switched off, the key is gone, so the JSON looks like a preset without one.
  expect(tuned.onChange).toHaveBeenLastCalledWith(red);
});

test("a coloured outline exposes its colour and tolerance", async () => {
  const signal: SubtitleSignal = {
    ...red,
    outline: { color: [0, 0, 0], tolerance: 5, min_contrast: 0, radius: 1 },
  };
  const { view, onChange } = renderControl(signal);
  expect(view.getByRole("button", { name: /Kolor obrysu dla koloru 1/ })).toBeInTheDocument();
  await fireEvent.input(view.getByLabelText("Tolerancja obrysu koloru 1"), {
    target: { value: "9" },
  });
  expect(onChange).toHaveBeenLastCalledWith({
    ...signal,
    outline: { ...signal.outline, tolerance: 9 },
  });
});

test("hovering the channel controls previews the signal; leaving clears it", async () => {
  const signal = { ...red, tolerance_rgb: [1, 2, 3] as [number, number, number] };
  const { view, onPreview } = renderControl(signal);
  const region = view.getByLabelText("Tolerancja R koloru 1").closest("[role=presentation]")!;
  await fireEvent.pointerEnter(region);
  expect(onPreview).toHaveBeenLastCalledWith(signal);
  await fireEvent.pointerLeave(region);
  expect(onPreview).toHaveBeenLastCalledWith(null);
});

test("the outline help shows at once on hover or focus, once, and never on click", async () => {
  const { view } = renderControl(red);
  const help = view.getByRole("button", { name: "Pomoc: Wymagaj obrysu" });
  // No delayed cursor tooltip: that and a click popover used to stack.
  expect(help).not.toHaveAttribute("data-tooltip");

  await fireEvent.pointerEnter(help);
  // Hidden only until floating-ui has placed it (one microtask).
  expect(await view.findAllByRole("tooltip")).toHaveLength(1);
  expect(view.getByRole("tooltip")).toHaveTextContent(/płaska plama/);
  expect(help).toHaveAccessibleDescription(/płaska plama/);
  await fireEvent.click(help);
  expect(view.getAllByRole("tooltip")).toHaveLength(1);
  await fireEvent.pointerLeave(help);
  expect(view.queryByRole("tooltip")).toBeNull();

  await fireEvent.click(help);
  expect(view.queryByRole("tooltip")).toBeNull();

  await fireEvent.focus(help);
  expect(await view.findByRole("tooltip")).toBeInTheDocument();
  await fireEvent.keyDown(help, { key: "Escape" });
  expect(view.queryByRole("tooltip")).toBeNull();
  await fireEvent.focus(help);
  await fireEvent.blur(help);
  expect(view.queryByRole("tooltip")).toBeNull();
});
