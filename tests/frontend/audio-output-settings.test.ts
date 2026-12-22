import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { commands } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import Sound from "../../src/routes/settings/sound/+page.svelte";
import { allSettings } from "./settings-fixture";
import { usePlatform } from "./platform-fixture";

beforeEach(() => {
  usePlatform();
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  settingsStore.cancelAll();
  settingsStore.state = allSettings();
  vi.spyOn(commands, "updateSoundSettings").mockImplementation(
    async (settings) => settings as never,
  );
  vi.spyOn(commands, "listAudioOutputDevices").mockResolvedValue([
    { id: "speakers", name: "Speakers" },
    { id: "headphones", name: "Headphones" },
  ]);
});

test("defaults to system output and persists a manual device or default reset", async () => {
  const view = render(Sound);
  await vi.advanceTimersByTimeAsync(0);
  const select = view.getByRole("combobox", { name: "Urządzenie wyjściowe" });
  expect(select).toHaveTextContent("Domyślne systemowe (automatycznie)");
  await fireEvent.click(select);
  await fireEvent.click(view.getByRole("option", { name: "Headphones" }));
  expect(settingsStore.state?.sound.output_device_id).toBe("headphones");
  await vi.advanceTimersByTimeAsync(500);
  expect(commands.updateSoundSettings).toHaveBeenLastCalledWith(
    expect.objectContaining({ output_device_id: "headphones" }),
  );
  await fireEvent.click(select);
  await fireEvent.click(view.getByRole("option", { name: "Domyślne systemowe (automatycznie)" }));
  await vi.advanceTimersByTimeAsync(500);
  expect(commands.updateSoundSettings).toHaveBeenLastCalledWith(
    expect.objectContaining({ output_device_id: null }),
  );
});

test("preserves full endpoint names and their stable selection IDs", async () => {
  const name = "Speakers (Actual audio interface)";
  vi.mocked(commands.listAudioOutputDevices).mockResolvedValue([
    { id: "stable-endpoint-id", name },
  ]);
  const view = render(Sound);
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(view.getByRole("combobox"));
  await fireEvent.click(view.getByRole("option", { name }));
  expect(settingsStore.state?.sound.output_device_id).toBe("stable-endpoint-id");
});

test("disconnection preserves the saved selection and reconnect refresh restores its name", async () => {
  settingsStore.state!.sound.output_device_id = "headphones";
  vi.mocked(commands.listAudioOutputDevices).mockResolvedValueOnce([]);
  const view = render(Sound);
  await vi.advanceTimersByTimeAsync(0);
  expect(view.getByRole("combobox")).toHaveTextContent("Zapisane urządzenie (niedostępne)");
  await vi.advanceTimersByTimeAsync(5000);
  expect(view.getByRole("combobox")).toHaveTextContent("Headphones");
  expect(settingsStore.state!.sound.output_device_id).toBe("headphones");
  expect(commands.updateSoundSettings).not.toHaveBeenCalled();
  view.unmount();
  const calls = vi.mocked(commands.listAudioOutputDevices).mock.calls.length;
  await vi.advanceTimersByTimeAsync(10000);
  expect(commands.listAudioOutputDevices).toHaveBeenCalledTimes(calls);
});

test("enumeration errors are recoverable and do not clear the saved device", async () => {
  settingsStore.state!.sound.output_device_id = "headphones";
  vi.mocked(commands.listAudioOutputDevices).mockRejectedValueOnce(
    new Error("device enumeration failed"),
  );
  const view = render(Sound);
  await vi.advanceTimersByTimeAsync(0);
  expect(view.getByRole("alert")).toHaveTextContent("device enumeration failed");
  expect(view.getByRole("combobox")).toHaveTextContent("Zapisane urządzenie (niedostępne)");
  await fireEvent.click(view.getByRole("button", { name: "Odśwież urządzenia" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
  expect(view.getByRole("combobox")).toHaveTextContent("Headphones");
});

test("pending enumeration is not duplicated and late responses after unmount are ignored", async () => {
  let finish!: (devices: never[]) => void;
  vi.mocked(commands.listAudioOutputDevices).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const view = render(Sound);
  await vi.advanceTimersByTimeAsync(10000);
  expect(commands.listAudioOutputDevices).toHaveBeenCalledOnce();
  view.unmount();
  finish([]);
  await vi.advanceTimersByTimeAsync(0);
  expect(commands.updateSoundSettings).not.toHaveBeenCalled();
});
