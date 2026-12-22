import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Picker from "#lib/components/session-wizard/portal-source-picker.svelte";
import { commands, type CaptureTarget, type CaptureTargetInfo } from "#lib/bindings.ts";
import { deferred } from "./deferred";

const portal = (id: string, name: string): CaptureTarget => ({ kind: "portal", id, name });

beforeEach(() => {
  vi.restoreAllMocks();
});

test("selects a portal source and shows its geometry and preview", async () => {
  const target = portal("portal-1", "Okno gry");
  vi.spyOn(commands, "selectPortalCaptureTarget").mockResolvedValue(target);
  const info = vi
    .spyOn(commands, "getCaptureTargetInfo")
    .mockResolvedValue({ target, width: 1280, height: 720 });
  const thumbnails = vi.spyOn(commands, "captureTargetThumbnails").mockResolvedValue({
    results: [{ target, data_url: "data:image/jpeg;base64,AA==", error: null }],
  });
  const onSelected = vi.fn();
  const onCleared = vi.fn();
  const view = render(Picker, { selected: null, onSelected, onCleared });

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await waitFor(() => expect(onSelected).toHaveBeenCalledWith(target));
  expect(onCleared).toHaveBeenCalledOnce();

  await view.rerender({ selected: target });
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
  expect(view.getByText("1280×720")).toBeInTheDocument();
  expect(info).toHaveBeenCalledWith(target);
  expect(thumbnails).toHaveBeenCalledWith([target]);
});

test("cancelling a reselection drops the invalidated source and retry can pick a new one", async () => {
  const first = portal("portal-1", "Okno A");
  const second = portal("portal-2", "Okno B");
  vi.spyOn(commands, "getCaptureTargetInfo").mockImplementation(async (target) => ({
    target,
    width: 100,
    height: 100,
  }));
  vi.spyOn(commands, "captureTargetThumbnails").mockImplementation(async (targets) => ({
    results: targets.map((target) => ({
      target,
      data_url: "data:image/jpeg;base64,AA==",
      error: null,
    })),
  }));
  const select = vi
    .spyOn(commands, "selectPortalCaptureTarget")
    .mockRejectedValueOnce("screen-cast source selection was cancelled: user dismissed")
    .mockResolvedValueOnce(second);
  const onSelected = vi.fn();
  const onCleared = vi.fn();
  const view = render(Picker, { selected: first, onSelected, onCleared });
  expect(await view.findByRole("img", { name: "Okno A" })).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Zmień źródło" }));
  await waitFor(() => expect(onCleared).toHaveBeenCalledOnce());
  await view.rerender({ selected: null });
  expect(await view.findByRole("alert")).toHaveTextContent("Nie wybrano nowego źródła");
  expect(view.getByRole("button", { name: "Spróbuj ponownie" })).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  await waitFor(() => expect(onSelected).toHaveBeenLastCalledWith(second));
  expect(select).toHaveBeenCalledTimes(2);

  await view.rerender({ selected: second });
  expect(await view.findByRole("img", { name: "Okno B" })).toBeInTheDocument();
});

test("late geometry from a replaced source cannot overwrite the new selection", async () => {
  const first = portal("portal-1", "Okno A");
  const second = portal("portal-2", "Okno B");
  const firstInfo = deferred<CaptureTargetInfo>();
  const secondInfo = deferred<CaptureTargetInfo>();
  const info = vi
    .spyOn(commands, "getCaptureTargetInfo")
    .mockImplementation((target) =>
      target.id === first.id ? firstInfo.promise : secondInfo.promise,
    );
  vi.spyOn(commands, "captureTargetThumbnails").mockImplementation(async (targets) => ({
    results: targets.map((target) => ({
      target,
      data_url: "data:image/jpeg;base64,AA==",
      error: null,
    })),
  }));
  vi.spyOn(commands, "selectPortalCaptureTarget").mockResolvedValue(second);
  const onSelected = vi.fn();
  const view = render(Picker, { selected: first, onSelected, onCleared: vi.fn() });
  await waitFor(() => expect(info).toHaveBeenCalledWith(first));

  await fireEvent.click(view.getByRole("button", { name: "Zmień źródło" }));
  await waitFor(() => expect(onSelected).toHaveBeenCalledWith(second));
  await view.rerender({ selected: second });
  await waitFor(() => expect(info).toHaveBeenCalledWith(second));

  secondInfo.resolve({ target: second, width: 640, height: 360 });
  expect(await view.findByText("640×360")).toBeInTheDocument();

  firstInfo.resolve({ target: first, width: 100, height: 50 });
  await Promise.resolve();
  expect(view.queryByText("100×50")).not.toBeInTheDocument();
  expect(view.getByText("640×360")).toBeInTheDocument();
});

test("a selection resolved after the picker is destroyed is released instead of published", async () => {
  const pending = deferred<CaptureTarget>();
  const target = portal("abandoned", "Okno");
  vi.spyOn(commands, "selectPortalCaptureTarget").mockReturnValue(pending.promise);
  const close = vi.spyOn(commands, "closePortalCaptureTarget").mockResolvedValue(null);
  const onSelected = vi.fn();
  const onCleared = vi.fn();
  const view = render(Picker, { selected: null, onSelected, onCleared });
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.unmount();

  pending.resolve(target);
  await waitFor(() => expect(close).toHaveBeenCalledWith("abandoned"));
  expect(onSelected).not.toHaveBeenCalled();
  expect(onCleared).toHaveBeenCalledOnce();
});

test("a stale pending selection closes only its own handle and leaves a newer source intact", async () => {
  const oldPending = deferred<CaptureTarget>();
  const newPending = deferred<CaptureTarget>();
  const oldTarget = portal("portal-old", "Stare okno");
  const newTarget = portal("portal-new", "Nowe okno");
  const select = vi
    .spyOn(commands, "selectPortalCaptureTarget")
    .mockReturnValueOnce(oldPending.promise)
    .mockReturnValueOnce(newPending.promise);
  vi.spyOn(commands, "getCaptureTargetInfo").mockImplementation(async (target) => ({
    target,
    width: 640,
    height: 360,
  }));
  vi.spyOn(commands, "captureTargetThumbnails").mockImplementation(async (targets) => ({
    results: targets.map((target) => ({
      target,
      data_url: "data:image/jpeg;base64,AA==",
      error: null,
    })),
  }));
  // The backend rejects a close that is no longer the live selection.
  const close = vi
    .spyOn(commands, "closePortalCaptureTarget")
    .mockRejectedValue("the portal source is not the active selection");
  const oldSelected = vi.fn();
  const oldView = render(Picker, { selected: null, onSelected: oldSelected, onCleared: vi.fn() });
  await fireEvent.click(oldView.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await oldView.unmount();

  const onSelected = vi.fn();
  const view = render(Picker, { selected: null, onSelected, onCleared: vi.fn() });
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  newPending.resolve(newTarget);
  await waitFor(() => expect(onSelected).toHaveBeenCalledWith(newTarget));
  await view.rerender({ selected: newTarget });
  expect(await view.findByRole("img", { name: "Nowe okno" })).toBeInTheDocument();

  oldPending.resolve(oldTarget);
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-old"));
  await Promise.resolve();
  expect(select).toHaveBeenCalledTimes(2);
  expect(onSelected).toHaveBeenCalledTimes(1);
  expect(onSelected).toHaveBeenCalledWith(newTarget);
  expect(oldSelected).not.toHaveBeenCalled();
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
  expect(view.getByRole("img", { name: "Nowe okno" })).toBeInTheDocument();
});

test("a non-portal backend target is rejected as a failed selection", async () => {
  vi.spyOn(commands, "selectPortalCaptureTarget").mockResolvedValue({ kind: "primary" });
  const onSelected = vi.fn();
  const view = render(Picker, { selected: null, onSelected, onCleared: vi.fn() });

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  expect(await view.findByRole("alert")).toHaveTextContent(
    "Nie udało się wybrać źródła przechwytywania",
  );
  expect(onSelected).not.toHaveBeenCalled();
  expect(view.getByRole("button", { name: "Spróbuj ponownie" })).toBeInTheDocument();
});

test("a failed geometry read is reported while the preview stays usable", async () => {
  const target = portal("portal-1", "Okno gry");
  vi.spyOn(commands, "getCaptureTargetInfo").mockRejectedValue("geometry failed");
  vi.spyOn(commands, "captureTargetThumbnails").mockResolvedValue({
    results: [{ target, data_url: "data:image/jpeg;base64,AA==", error: null }],
  });
  const view = render(Picker, { selected: target, onSelected: vi.fn(), onCleared: vi.fn() });

  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
  expect(view.getByText("Nie udało się odczytać rozmiaru źródła")).toBeInTheDocument();
});

test("a rejected preview request is non-blocking and can be refreshed", async () => {
  const target = portal("portal-1", "Okno gry");
  vi.spyOn(commands, "getCaptureTargetInfo").mockResolvedValue({
    target,
    width: 1920,
    height: 1080,
  });
  vi.spyOn(commands, "captureTargetThumbnails")
    .mockRejectedValueOnce("preview crashed")
    .mockResolvedValueOnce({
      results: [{ target, data_url: "data:image/jpeg;base64,CC==", error: null }],
    });
  const view = render(Picker, { selected: target, onSelected: vi.fn(), onCleared: vi.fn() });

  expect(await view.findByText("Brak podglądu źródła")).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Odśwież podgląd źródła" }));
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
});

test("a preview failure leaves the source usable and can be refreshed", async () => {
  const target = portal("portal-1", "Okno gry");
  vi.spyOn(commands, "getCaptureTargetInfo").mockResolvedValue({
    target,
    width: 1920,
    height: 1080,
  });
  vi.spyOn(commands, "captureTargetThumbnails")
    .mockResolvedValueOnce({
      results: [{ target, data_url: null, error: "no frame available" }],
    })
    .mockResolvedValueOnce({
      results: [{ target, data_url: "data:image/jpeg;base64,BB==", error: null }],
    });
  const view = render(Picker, { selected: target, onSelected: vi.fn(), onCleared: vi.fn() });

  expect(await view.findByText("Brak podglądu źródła")).toBeInTheDocument();
  const refresh = view.getByRole("button", { name: "Odśwież podgląd źródła" });
  expect(refresh).toHaveAttribute("data-tooltip", "no frame available");
  await fireEvent.click(refresh);
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
});
