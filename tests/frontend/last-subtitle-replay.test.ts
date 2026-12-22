import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor, type RenderResult } from "@testing-library/svelte";
import System from "../../src/routes/settings/system/+page.svelte";
import SessionPage from "../../src/routes/session/+page.svelte";
import { commands, events, type VoicePack_Serialize } from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
import { allSettings } from "./settings-fixture";
import { usePlatform } from "./platform-fixture";
import { page } from "$app/state";
import { deferred } from "./deferred";

vi.mock("$app/state", () => ({ page: { state: {} } }));

const toggleName = "Pomijaj powtórki ostatniej kwestii";

beforeEach(() => {
  usePlatform();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  Element.prototype.scrollIntoView = vi.fn();
  overlayStatusStore.dispose();
  settingsStore.state = allSettings();
  settingsStore.error = null;
  settingsStore.systemError = null;
  settingsStore.loading = false;
  sessionStore.status = "Idle";
  sessionStore.voicePackId = null;
  sessionStore.source = null;
  sessionStore.lines = [];
  sessionStore.portalRelease = null;
  sessionStore.releasedPortalTargets = new Set();
  vi.spyOn(sessionStore, "hydrate").mockResolvedValue();
  vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(vi.fn());
  page.state = {};
  vi.spyOn(commands, "listVoicePacks").mockResolvedValue([
    { id: "pack", name: "Game pack", preset: {}, plugin: {} } as VoicePack_Serialize,
  ]);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 1, name: "Primary", width: 1920, height: 1080, is_primary: true },
  ]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([]);
  vi.spyOn(commands, "listLibrary").mockResolvedValue([]);
  vi.spyOn(commands, "captureTargetThumbnails").mockResolvedValue({ results: [] });
  vi.spyOn(commands, "getVoicePackLanguages").mockResolvedValue(["pl"]);
  vi.spyOn(commands, "startSession").mockResolvedValue(null);
  vi.spyOn(commands, "stopSession").mockResolvedValue(null);
  vi.spyOn(commands, "updateSystemSettings").mockImplementation(async (s) => s as never);
  vi.spyOn(events.overlayStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getOverlayStatus").mockResolvedValue({
    state: "idle",
    reason: null,
    recovery: null,
  });
});
afterEach(() => {
  settingsStore.cancelAll();
  vi.unstubAllGlobals();
});

/** Start opens the target picker; choosing the primary screen starts the session. */
async function startOnPrimaryScreen(view: RenderResult<typeof SessionPage>) {
  await fireEvent.click(await view.findByRole("option", { name: "Game pack" }));
  await view.findByText("Polski");
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  await fireEvent.click(await view.findByRole("button", { name: /Ekran główny/ }));
}

test("the replay option lives in Settings and Session no longer shows it", async () => {
  const system = render(System);
  const settingsSwitch = system.getByRole("switch", { name: toggleName });
  expect(settingsSwitch).toBeChecked();
  await fireEvent.click(settingsSwitch);
  expect(settingsSwitch).not.toBeChecked();
  await expect(settingsStore.flushSystem()).resolves.toBe(true);
  expect(commands.updateSystemSettings).toHaveBeenLastCalledWith(
    expect.objectContaining({ suppress_last_subtitle_replay: false }),
  );
  system.unmount();

  const session = render(SessionPage);
  await session.findByRole("button", { name: "Uruchom sesję" });
  expect(session.queryByRole("switch", { name: toggleName })).not.toBeInTheDocument();
});

test("Start waits for a replay write left pending on Settings", async () => {
  const system = render(System);
  await fireEvent.click(system.getByRole("switch", { name: toggleName }));
  expect(system.getByRole("switch", { name: toggleName })).not.toBeChecked();
  system.unmount();

  const saved = deferred<ReturnType<typeof allSettings>["system"]>();
  vi.mocked(commands.updateSystemSettings).mockReturnValueOnce(saved.promise);

  const view = render(SessionPage);
  await startOnPrimaryScreen(view);
  expect(commands.updateSystemSettings).toHaveBeenCalledOnce();
  expect(commands.startSession).not.toHaveBeenCalled();

  saved.resolve({ ...allSettings().system, suppress_last_subtitle_replay: false });
  await waitFor(() => expect(commands.startSession).toHaveBeenCalledOnce());
  expect(commands.startSession).toHaveBeenCalledWith("pack", "Ocr", { kind: "primary" }, "pl");
  expect(vi.mocked(commands.updateSystemSettings).mock.invocationCallOrder[0]).toBeLessThan(
    vi.mocked(commands.startSession).mock.invocationCallOrder[0],
  );
});

test("failed save restores the persisted value on Settings", async () => {
  vi.mocked(commands.updateSystemSettings).mockRejectedValueOnce("DB locked");
  const system = render(System);
  await fireEvent.click(system.getByRole("switch", { name: toggleName }));
  await expect(settingsStore.flushSystem()).resolves.toBe(false);
  expect(system.getByRole("switch", { name: toggleName })).toBeChecked();
  expect(
    system.getByText("Nie udało się zapisać ustawienia — przywrócono poprzednią wartość."),
  ).toBeInTheDocument();
});

test("a failed replay save blocks Start and explains why", async () => {
  const system = render(System);
  await fireEvent.click(system.getByRole("switch", { name: toggleName }));
  system.unmount();
  vi.mocked(commands.updateSystemSettings).mockRejectedValueOnce("DB locked");

  const view = render(SessionPage);
  await startOnPrimaryScreen(view);

  expect(
    await view.findByText("Nie udało się zapisać ustawień przed startem. Spróbuj ponownie."),
  ).toBeInTheDocument();
  expect(commands.startSession).not.toHaveBeenCalled();
});
