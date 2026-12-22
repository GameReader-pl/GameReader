import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Picker from "#lib/components/session-wizard/capture-target-picker.svelte";
import { commands, type WindowInfo } from "#lib/bindings.ts";
import { deferred } from "./deferred";

const game: WindowInfo = {
  hwnd: 12,
  title: "Game",
  app_name: "game.exe",
  pid: 2,
  geometry: { x: 0, y: 0, width: 1280, height: 720 },
  minimized: false,
};
beforeEach(() => {
  localStorage.clear();
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 1, name: "Primary", width: 1920, height: 1080, is_primary: true },
    { id: 2, name: "Second", width: 1280, height: 720, is_primary: false },
  ]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([
    game,
    { ...game, hwnd: 13, title: "Hidden", minimized: true },
  ]);
  vi.spyOn(commands, "listCaptureDevices").mockResolvedValue([]);
  vi.spyOn(commands, "captureTargetThumbnails").mockImplementation(async (targets) => ({
    results: targets.map((target) => ({
      target,
      data_url: "data:image/jpeg;base64,AA==",
      error: null,
    })),
  }));
});

test.each(["Ekran główny", "Second", "Game"])(
  "OCR selects %s and batches previews without minimized windows",
  async (label) => {
    const onConfirm = vi.fn();
    const view = render(Picker, {
      open: true,
      mode: "Ocr",
      selected: { kind: "primary" },
      onConfirm,
    });
    await view.findByRole("img", { name: label });
    expect(view.getByText("zminimalizowane")).toBeInTheDocument();
    expect(commands.captureTargetThumbnails).toHaveBeenCalledWith([
      { kind: "primary" },
      { kind: "monitor", id: 2 },
      { kind: "window", hwnd: 12, title: "Game" },
    ]);
    await fireEvent.click(view.getByRole("button", { name: new RegExp(label) }));
    expect(onConfirm).toHaveBeenCalledWith(
      label === "Game"
        ? { kind: "window", hwnd: 12, title: "Game" }
        : label === "Second"
          ? { kind: "monitor", id: 2 }
          : { kind: "primary" },
      label === "Game" ? game : null,
      label,
    );
    expect(view.queryByRole("dialog")).not.toBeInTheDocument();
  },
);

test("HOOK skips monitors and can select a minimized window without a preview", async () => {
  const onConfirm = vi.fn();
  const view = render(Picker, {
    open: true,
    mode: "Hook",
    selected: { kind: "window", hwnd: 13, title: "Hidden" },
    onConfirm,
  });
  await fireEvent.click(await view.findByRole("button", { name: /Hidden/ }));
  expect(commands.listMonitors).not.toHaveBeenCalled();
  expect(commands.listCaptureDevices).not.toHaveBeenCalled();
  expect(onConfirm).toHaveBeenCalledWith(
    { kind: "window", hwnd: 13, title: "Hidden" },
    expect.objectContaining({ minimized: true }),
    "Hidden",
  );
});

test("metadata errors can be retried and empty results are explained", async () => {
  vi.mocked(commands.listWindows).mockRejectedValueOnce("Enumeration failed").mockResolvedValue([]);
  vi.mocked(commands.listMonitors).mockResolvedValue([]);
  const view = render(Picker, { open: true, mode: "Ocr", selected: null, onConfirm: vi.fn() });
  expect(await view.findByRole("alert")).toHaveTextContent("Enumeration failed");
  await fireEvent.click(view.getByRole("button", { name: "Odśwież" }));
  await waitFor(() => expect(view.queryByRole("alert")).not.toBeInTheDocument());
  expect(view.getByText("Brak dostępnych celów przechwytywania.")).toBeInTheDocument();
});

test("preview errors leave targets selectable and refresh retries capture", async () => {
  vi.mocked(commands.captureTargetThumbnails)
    .mockRejectedValueOnce("Capture failed")
    .mockResolvedValue({
      results: [{ target: { kind: "primary" }, data_url: null, error: "No frame" }],
    });
  const view = render(Picker, {
    open: true,
    mode: "Ocr",
    selected: { kind: "monitor", id: 2 },
    onConfirm: vi.fn(),
  });
  expect(await view.findByRole("alert")).toHaveTextContent("Capture failed");
  await fireEvent.click(view.getByRole("button", { name: "Odśwież" }));
  await waitFor(() => expect(view.queryByRole("alert")).not.toBeInTheDocument());
  expect(view.getByRole("button", { name: /Ekran główny/ })).toBeEnabled();
  expect(view.getByText("brak podglądu")).toBeInTheDocument();
});

test("closing ignores late metadata and reopening loads fresh targets", async () => {
  const pending = deferred<WindowInfo[]>();
  vi.mocked(commands.listWindows).mockReturnValueOnce(pending.promise).mockResolvedValue([]);
  const view = render(Picker, { open: true, mode: "Hook", selected: null, onConfirm: vi.fn() });
  await waitFor(() => expect(commands.listWindows).toHaveBeenCalledOnce());
  await view.rerender({ open: false });
  pending.resolve([game]);
  await view.rerender({ open: true });
  expect(await view.findByText("Brak dostępnych celów przechwytywania.")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: /Game/ })).not.toBeInTheDocument();
});

const card = { id: "usb#vid_0fd9&pid_006a", name: "HD60 S+" };

test("OCR offers capture cards in their own preview batch and selects them", async () => {
  vi.mocked(commands.listCaptureDevices).mockResolvedValue([card]);
  const devicePreview = deferred<Awaited<ReturnType<typeof commands.captureTargetThumbnails>>>();
  vi.mocked(commands.captureTargetThumbnails).mockImplementation(async (targets) =>
    targets[0]?.kind === "device"
      ? devicePreview.promise
      : {
          results: targets.map((target) => ({
            target,
            data_url: "data:image/jpeg;base64,AA==",
            error: null,
          })),
        },
  );
  const onConfirm = vi.fn();
  const view = render(Picker, {
    open: true,
    mode: "Ocr",
    selected: { kind: "device", ...card },
    onConfirm,
  });

  expect(await view.findByText("Karty przechwytywania")).toBeInTheDocument();
  // A slow card does not hold the screen previews back.
  expect(await view.findByRole("img", { name: "Game" })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "HD60 S+" })).not.toBeInTheDocument();
  expect(commands.captureTargetThumbnails).toHaveBeenCalledWith([{ kind: "device", ...card }]);

  devicePreview.resolve({
    results: [{ target: { kind: "device", ...card }, data_url: null, error: "device in use" }],
  });
  expect(await view.findByText("brak obrazu")).toBeInTheDocument();
  expect(view.getByText("brak obrazu").parentElement).toHaveAttribute(
    "data-tooltip",
    "device in use",
  );

  await fireEvent.click(view.getByRole("button", { name: /HD60 S\+/ }));
  expect(onConfirm).toHaveBeenCalledWith({ kind: "device", ...card }, null, "HD60 S+");
});

test("a platform without capture-card support never enumerates devices", async () => {
  const view = render(Picker, {
    open: true,
    mode: "Ocr",
    selected: null,
    onConfirm: vi.fn(),
    devicesSupported: false,
  });
  expect(await view.findByRole("button", { name: /Game/ })).toBeEnabled();
  expect(commands.listCaptureDevices).not.toHaveBeenCalled();
  expect(view.queryByText("Karty przechwytywania")).not.toBeInTheDocument();
});

test("a failed capture-card listing keeps screens and windows usable", async () => {
  vi.mocked(commands.listCaptureDevices).mockRejectedValue("Media Foundation is unavailable");
  const view = render(Picker, { open: true, mode: "Ocr", selected: null, onConfirm: vi.fn() });
  expect(await view.findByRole("alert")).toHaveTextContent("Media Foundation is unavailable");
  expect(await view.findByRole("button", { name: /Game/ })).toBeEnabled();
  expect(view.queryByText("Karty przechwytywania")).not.toBeInTheDocument();
});
