import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import CoverCropper from "#lib/components/pack-builder/cover-cropper.svelte";
import StepCover from "#lib/components/pack-builder/step-cover.svelte";
import { PackWizardState } from "#lib/components/pack-builder/wizard-state.svelte.ts";
import { commands } from "#lib/bindings.ts";
import * as dialog from "@tauri-apps/plugin-dialog";

vi.mock("@tauri-apps/plugin-dialog");

beforeEach(() => {
  // The cropper watches its frame with a `ResizeObserver` so the initial
  // cover-fill zoom completes even when `getBoundingClientRect` reads 0×0
  // mid-layout; jsdom has no native implementation.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => vi.unstubAllGlobals());

async function loadImage(view: {
  getByAltText: (text: string) => HTMLElement;
  getByRole: (role: string, options?: { name?: RegExp | string }) => HTMLElement;
}) {
  const img = view.getByAltText("Źródło okładki");
  Object.defineProperties(img, { naturalWidth: { value: 920 }, naturalHeight: { value: 430 } });
  const canvas = view.getByRole("group", { name: /Podgląd kadrowania okładki/ });
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 460, 215));
  await fireEvent.load(img);
  return canvas;
}

test("a source at the target size reads 100 % and fills the frame", async () => {
  const onCropChange = vi.fn();
  const view = render(CoverCropper, {
    sourcePath: "data:image/png;base64,",
    onCropChange,
    onApply: vi.fn(),
    onCancel: vi.fn(),
  });
  const img = view.getByAltText("Źródło okładki");
  Object.defineProperties(img, { naturalWidth: { value: 460 }, naturalHeight: { value: 215 } });
  const canvas = view.getByRole("group", { name: /Podgląd kadrowania okładki/ });
  // The frame is a CSS box scaled to the stage column — far wider than 460
  // device px — which is exactly why zoom cannot mean "natural pixel size".
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 745, 348.15));
  await fireEvent.load(img);
  expect(view.getByText("100%")).toBeInTheDocument();
  expect(onCropChange).toHaveBeenLastCalledWith({ x: 0, y: 0, width: 460, height: 215 }, "Jpeg");
  // Filling is the floor of the range: there is nothing to zoom out to.
  expect(view.getByRole("button", { name: "Pomniejsz" })).toBeDisabled();
});

test("cropper publishes live crop and format changes and applies the visible crop", async () => {
  const onCropChange = vi.fn();
  const onApply = vi.fn();
  const onCancel = vi.fn();
  const view = render(CoverCropper, {
    sourcePath: "data:image/png;base64,",
    onCropChange,
    onApply,
    onCancel,
  });
  const canvas = await loadImage(view);
  // The cropper starts filled (object-cover): a 920×430 source over a
  // 460×215 frame is exactly double, so the fill-zoom crop is the whole
  // image — the old "100 % natural size" default used to strand this same
  // image as a tiny 460×215 box inside the frame instead.
  expect(onCropChange).toHaveBeenLastCalledWith({ x: 0, y: 0, width: 920, height: 430 }, "Jpeg");
  await fireEvent.click(view.getByRole("button", { name: "PNG" }));
  expect(onCropChange.mock.lastCall?.[1]).toBe("Png");
  // At fill zoom for an exactly-proportioned image there is no slack in
  // either axis, so nudging is a clamped no-op until the author zooms in.
  await fireEvent.keyDown(canvas, { key: "ArrowLeft" });
  expect(onCropChange.mock.lastCall?.[0]).toEqual({ x: 0, y: 0, width: 920, height: 430 });
  await fireEvent.click(view.getByRole("button", { name: "Powiększ" }));
  const zoomedIn = onCropChange.mock.lastCall?.[0];
  expect(zoomedIn.width).toBeLessThan(920);
  expect(zoomedIn.height).toBeLessThan(430);
  await fireEvent.keyDown(canvas, { key: "ArrowLeft" });
  // Nudging left moves the image left, so the visible source window moves
  // right — its x grows without changing size.
  expect(onCropChange.mock.lastCall?.[0].x).toBeGreaterThan(zoomedIn.x);
  expect(onCropChange.mock.lastCall?.[0].width).toBe(zoomedIn.width);
  await fireEvent.click(view.getByRole("button", { name: "Zapisz kadr" }));
  expect(onApply).toHaveBeenLastCalledWith(onCropChange.mock.lastCall?.[0], "Png");
  await fireEvent.click(view.getByRole("button", { name: "Wypełnij" }));
  expect(onCropChange).toHaveBeenLastCalledWith({ x: 0, y: 0, width: 920, height: 430 }, "Png");
  await fireEvent.click(view.getByRole("button", { name: "Anuluj" }));
  expect(onCancel).toHaveBeenCalledOnce();
});

test("choosing a cover stages the cropper output and cancelling clears it", async () => {
  vi.mocked(dialog.open).mockResolvedValue("C:/art.png");
  vi.spyOn(commands, "readImageFile").mockResolvedValue("data:image/png;base64,");
  const wizard = new PackWizardState();
  const view = render(StepCover, { wizard, onSkip: vi.fn() });
  await fireEvent.click(view.getByRole("button", { name: "Wybierz" }));
  await waitFor(() => expect(view.getByAltText("Źródło okładki")).toBeInTheDocument());
  await loadImage(view);
  await fireEvent.click(view.getByRole("button", { name: "PNG" }));
  expect(wizard.pendingCover).toEqual({
    sourcePath: "C:/art.png",
    format: "Png",
    crop: { x: 0, y: 0, width: 920, height: 430 },
  });
  await fireEvent.click(view.getByRole("button", { name: "Anuluj" }));
  expect(wizard.pendingCover).toBeNull();
  expect(view.getByRole("button", { name: "Wybierz" })).toBeInTheDocument();
});
