import { beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import Shortcuts from "../../src/routes/settings/shortcuts/+page.svelte";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { shortcutStatusStore } from "#lib/stores/shortcut-status.svelte.ts";
import { commands, events } from "#lib/bindings.ts";
import { allSettings } from "./settings-fixture";
import { allRegisteredShortcutStatus } from "./shortcut-status-fixture";
import { usePlatform } from "./platform-fixture";
beforeEach(() => {
  usePlatform();
  shortcutStatusStore.dispose();
  settingsStore.state = allSettings();
  vi.spyOn(events.shortcutsStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getShortcutStatus").mockResolvedValue(allRegisteredShortcutStatus());
  vi.spyOn(commands, "retryShortcutRegistration").mockResolvedValue(null);
  vi.spyOn(commands, "updateShortcutsSettings").mockImplementation(async (settings) => settings);
});
test.each([
  ["CommandOrControl", "Ctrl"],
  ["PageDown", "Page Down"],
  ["ArrowUp", "↑"],
  ["ArrowDown", "↓"],
  ["ArrowLeft", "←"],
  ["ArrowRight", "→"],
  ["Enter", "Enter"],
  ["Tab", "Tab"],
  ["Space", "Space"],
  ["Backspace", "Backspace"],
  ["Delete", "Delete"],
  ["Home", "Home"],
  ["End", "End"],
  ["Escape", "Esc"],
  ["AudioVolumeUp", "Volume Up"],
  ["AudioVolumeDown", "Volume Down"],
  ["AudioMute", "Mute"],
  ["KeyZ", "Z"],
  ["Digit7", "7"],
  ["Numpad5", "Num 5"],
  ["F12", "F12"],
  ["", "Brak"],
])("shortcut %s is displayed as %s", (accelerator, label) => {
  settingsStore.state!.shortcuts.bindings = [{ action: "VolumeUp", accelerator }];
  const view = render(Shortcuts);
  expect(view.getAllByRole("button", { name: label }).length).toBeGreaterThan(0);
});
test("shortcut capture ignores bare modifiers, rejects conflicts, and accepts platform modifiers and space", async () => {
  const view = render(Shortcuts);
  await fireEvent.click(view.getByRole("button", { name: "Page Up" }));
  for (const code of [
    "ControlLeft",
    "ControlRight",
    "ShiftLeft",
    "ShiftRight",
    "AltLeft",
    "AltRight",
    "MetaLeft",
    "MetaRight",
    "",
  ]) {
    await fireEvent.keyDown(window, { code, key: "" });
    expect(commands.updateShortcutsSettings).not.toHaveBeenCalled();
  }
  await fireEvent.keyDown(window, { code: "PageDown", key: "PageDown" });
  expect(commands.updateShortcutsSettings).not.toHaveBeenCalled();
  expect(settingsStore.state!.shortcuts.bindings[0].accelerator).toBe("PageUp");
  await fireEvent.click(view.getByRole("button", { name: "Page Up" }));
  await fireEvent.keyDown(window, { code: "Space", key: " ", metaKey: true, altKey: true });
  expect(settingsStore.state!.shortcuts.bindings[0].accelerator).toBe("Alt+Meta+Space");
  await fireEvent.click(view.getByRole("button", { name: "Alt + Meta + Space" }));
  await fireEvent.keyDown(window, { code: "", key: "F9", ctrlKey: true, metaKey: true });
  expect(settingsStore.state!.shortcuts.bindings[0].accelerator).toBe("CommandOrControl+F9");
});
