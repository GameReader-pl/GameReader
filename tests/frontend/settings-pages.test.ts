import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, within } from "@testing-library/svelte";
import { commands, events } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { shortcutStatusStore } from "#lib/stores/shortcut-status.svelte.ts";
import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";
import Sound from "../../src/routes/settings/sound/+page.svelte";
import System from "../../src/routes/settings/system/+page.svelte";
import Overlay from "../../src/routes/settings/overlay/+page.svelte";
import Developer from "../../src/routes/settings/developer/+page.svelte";
import Shortcuts from "../../src/routes/settings/shortcuts/+page.svelte";
import { allSettings } from "./settings-fixture";
import { usePlatform } from "./platform-fixture";
import { allRegisteredShortcutStatus } from "./shortcut-status-fixture";

beforeEach(() => {
  usePlatform();
  vi.useFakeTimers();
  shortcutStatusStore.dispose();
  vi.spyOn(events.shortcutsStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getShortcutStatus").mockResolvedValue(allRegisteredShortcutStatus());
  vi.spyOn(commands, "retryShortcutRegistration").mockResolvedValue(null);
  settingsStore.cancelAll();
  settingsStore.state = allSettings();
  vi.spyOn(commands, "listAudioOutputDevices").mockResolvedValue([]);
  vi.spyOn(commands, "updateSoundSettings").mockImplementation(
    async (settings) => settings as never,
  );
  vi.spyOn(commands, "updateSystemSettings").mockImplementation(
    async (settings) => settings as never,
  );
  vi.spyOn(commands, "updateOverlaySettings").mockImplementation(async (settings) => settings);
  vi.spyOn(commands, "updateDeveloperSettings").mockImplementation(async (settings) => settings);
  vi.spyOn(commands, "updateShortcutsSettings").mockImplementation(async (settings) => settings);
});

test("sound controls preview and persist volume, ducking and SFX settings", async () => {
  const view = render(Sound);
  expect(view.getByRole("heading", { name: "Dźwięk" })).toBeInTheDocument();
  const sliders = ["Głośność", "Poziom wyciszenia", "Głośność dźwięków"].map((name) =>
    view.getByRole("slider", { name }),
  );
  expect(sliders[0]).toHaveAccessibleDescription("100% = poziom nominalny.");
  for (const slider of sliders) await fireEvent.keyDown(slider, { key: "ArrowRight" });
  await vi.advanceTimersByTimeAsync(500);
  expect(commands.updateSoundSettings).toHaveBeenCalled();
  expect(settingsStore.state?.sound.volume).toBeGreaterThan(100);
  const switches = view.getAllByRole("switch");
  for (const control of switches) await fireEvent.click(control);
  await vi.advanceTimersByTimeAsync(0);
  expect(settingsStore.state?.sound.audio_ducking).toBe(false);
  expect(settingsStore.state?.sound.sfx_enabled).toBe(false);
});

test("system page batches toggles and UI scale changes", async () => {
  const view = render(System);
  expect(view.getByRole("heading", { name: "System" })).toBeInTheDocument();
  for (const name of [
    "Sprawdzaj aktualizacje automatycznie",
    "Minimalizuj do zasobnika",
    "Zamknij okno po uruchomieniu sesji",
    "Pomijaj powtórki ostatniej kwestii",
  ]) {
    await fireEvent.click(view.getByRole("switch", { name }));
  }
  await fireEvent.keyDown(view.getByRole("slider", { name: "Skalowanie interfejsu" }), {
    key: "ArrowRight",
  });
  await vi.advanceTimersByTimeAsync(500);
  expect(commands.updateSystemSettings).toHaveBeenCalledOnce();
  expect(settingsStore.state?.system).toMatchObject({
    check_updates_automatically: false,
    minimize_to_tray: false,
    destroy_window_on_session_start: false,
    suppress_last_subtitle_replay: false,
  });
  expect(settingsStore.state?.system.ui_scale_percent).toBeGreaterThan(100);
});

test("overlay switches save the corresponding content preferences", async () => {
  const view = render(Overlay);
  expect(view.getByRole("heading", { name: "Nakładka" })).toBeInTheDocument();
  for (const control of view.getAllByRole("switch").reverse()) await fireEvent.click(control);
  await vi.advanceTimersByTimeAsync(0);
  expect(commands.updateOverlaySettings).toHaveBeenCalled();
  expect(settingsStore.state?.overlay.enabled).toBe(false);
});

test("developer settings enable tools and request onboarding", async () => {
  const view = render(Developer);
  await fireEvent.click(view.getByRole("switch"));
  expect(commands.updateDeveloperSettings).toHaveBeenCalledWith({ developer_mode: true });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom" }));
  expect(onboardingStore.consume()).toBe(true);
});

test("shortcut recorder captures an accelerator, cancels with Escape and resets defaults", async () => {
  const view = render(Shortcuts);
  const first = view.getByRole("button", { name: "Page Up" });
  await fireEvent.click(first);
  await fireEvent.keyDown(window, { key: "Control", code: "ControlLeft", ctrlKey: true });
  expect(commands.updateShortcutsSettings).not.toHaveBeenCalled();
  await fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true, shiftKey: true });
  await vi.advanceTimersByTimeAsync(0);
  expect(settingsStore.state?.shortcuts.bindings[0].accelerator).toBe(
    "CommandOrControl+Shift+KeyK",
  );
  await fireEvent.click(view.getByRole("button", { name: /Ctrl.*Shift.*K/ }));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(commands.updateShortcutsSettings).toHaveBeenCalledOnce();
  await fireEvent.click(view.getByRole("button", { name: "Resetuj" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(settingsStore.state?.shortcuts.bindings[0].accelerator).toBe("PageUp");
});

test("session shortcut has concise copy, can be rebound and resets to Home", async () => {
  const view = render(Shortcuts);
  const home = view.getByRole("region", { name: "Zatrzymaj sesję / pokaż okno sesji" });
  expect(home).toHaveTextContent("Home");
  expect(home).toHaveTextContent("Zatrzymuje lektora i otwiera sesję.");
  expect(commands.updateShortcutsSettings).not.toHaveBeenCalled();

  await fireEvent.click(view.getByRole("button", { name: "Home" }));
  await fireEvent.keyDown(window, { key: "k", code: "KeyK" });
  await vi.advanceTimersByTimeAsync(0);
  expect(
    settingsStore.state?.shortcuts.bindings.find((b) => b.action === "ShowSession")?.accelerator,
  ).toBe("KeyK");
  expect(commands.updateShortcutsSettings).toHaveBeenLastCalledWith(settingsStore.state?.shortcuts);
  await fireEvent.click(view.getByRole("button", { name: "Resetuj" }));
  await vi.advanceTimersByTimeAsync(0);

  expect(home).toHaveTextContent("Home");
  expect(
    settingsStore.state?.shortcuts.bindings.find((b) => b.action === "ShowSession")?.accelerator,
  ).toBe("Home");
  expect(commands.updateShortcutsSettings).toHaveBeenLastCalledWith(allSettings().shortcuts);
});

test("skip shortcut can be rebound and resets to End without changing Home", async () => {
  const view = render(Shortcuts);
  const skip = view.getByRole("region", { name: "Pomiń" });
  expect(
    view
      .getAllByRole("region")
      .slice(0, 2)
      .map((row) => row.getAttribute("aria-label")),
  ).toEqual(["Zatrzymaj sesję / pokaż okno sesji", "Pomiń"]);
  expect(skip.querySelector("svg.lucide-skip-forward")).not.toBeNull();
  expect(skip.querySelector("svg.lucide-gauge")).toBeNull();
  expect(skip).toHaveTextContent("End");
  expect(skip).toHaveTextContent("Sesja pozostaje aktywna.");
  await fireEvent.click(view.getByRole("button", { name: "End" }));
  await fireEvent.keyDown(window, { key: "F9", code: "F9" });
  await vi.advanceTimersByTimeAsync(0);
  expect(
    settingsStore.state?.shortcuts.bindings.find((b) => b.action === "Skip")?.accelerator,
  ).toBe("F9");
  expect(commands.updateShortcutsSettings).toHaveBeenLastCalledWith(settingsStore.state?.shortcuts);
  await fireEvent.click(view.getByRole("button", { name: "Resetuj" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(skip).toHaveTextContent("End");
  expect(view.getByRole("button", { name: "Home" })).toBeInTheDocument();
  expect(commands.updateShortcutsSettings).toHaveBeenLastCalledWith(allSettings().shortcuts);
});

test("the sound page sets the voice clip queue limit, including no limit", async () => {
  const view = render(Sound);
  const group = await view.findByRole("radiogroup", { name: "Kolejka kwestii" });
  expect(within(group).getByRole("radio", { name: "3" })).toHaveAttribute("aria-checked", "true");
  await fireEvent.click(within(group).getByRole("radio", { name: "Bez limitu" }));
  settingsStore.flushAll();
  await vi.waitFor(() => expect(commands.updateSoundSettings).toHaveBeenCalled());
  expect(commands.updateSoundSettings).toHaveBeenLastCalledWith(
    expect.objectContaining({ max_queued_clips: null }),
  );
});

test("the system page switches the app theme", async () => {
  const view = render(System);
  const group = view.getByRole("radiogroup", { name: "Motyw" });
  const light = within(group).getByRole("radio", { name: "Jasny" });
  const dark = within(group).getByRole("radio", { name: "Ciemny" });
  await fireEvent.click(light);
  await vi.waitFor(() => expect(light).toHaveAttribute("aria-checked", "true"));
  expect(dark).toHaveAttribute("aria-checked", "false");
  await fireEvent.click(dark);
  await vi.waitFor(() => expect(dark).toHaveAttribute("aria-checked", "true"));
});
