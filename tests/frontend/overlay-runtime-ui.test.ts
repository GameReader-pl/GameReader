import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import Page from "../../src/routes/session/+page.svelte";
import { commands, events } from "#lib/bindings.ts";
import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { page } from "$app/state";
import { allSettings } from "./settings-fixture";
import { linuxOverlayCapabilities, usePlatform } from "./platform-fixture";

vi.mock("$app/state", () => ({ page: { state: {} } }));

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  Element.prototype.scrollIntoView = vi.fn();
  overlayStatusStore.dispose();
  usePlatform(linuxOverlayCapabilities());
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  sessionStore.status = "Listening";
  sessionStore.voicePackId = null;
  sessionStore.source = null;
  sessionStore.lines = [];
  sessionStore.portalRelease = null;
  sessionStore.releasedPortalTargets = new Set();
  vi.spyOn(sessionStore, "hydrate").mockResolvedValue();
  vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(vi.fn());
  page.state = {};
  vi.spyOn(commands, "listVoicePacks").mockResolvedValue([]);
  vi.spyOn(commands, "listLibrary").mockResolvedValue([]);
  vi.spyOn(commands, "stopSession").mockResolvedValue(null);
  vi.spyOn(commands, "toggleOverlay").mockResolvedValue(true);
  vi.spyOn(commands, "selectPortalCaptureTarget").mockResolvedValue({
    kind: "portal",
    id: "portal-1",
    name: "Monitor",
  });
  vi.spyOn(commands, "getCaptureTargetInfo").mockResolvedValue({
    target: { kind: "portal", id: "portal-1", name: "Monitor" },
    width: 1920,
    height: 1080,
  });
  vi.spyOn(commands, "captureTargetThumbnails").mockResolvedValue({ results: [] });
  vi.spyOn(events.overlayStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getOverlayStatus").mockResolvedValue({
    state: "idle",
    reason: null,
    recovery: null,
  });
});

afterEach(() => {
  overlayStatusStore.dispose();
  vi.unstubAllGlobals();
});

test("a retained renderer failure is visible in the active session and retries the real toggle", async () => {
  const reason = "could not create the overlay renderer: no GL context";
  vi.mocked(commands.getOverlayStatus)
    .mockResolvedValueOnce({ state: "failed", reason, recovery: "retry" })
    .mockResolvedValueOnce({ state: "visible", reason: null, recovery: null });

  const view = render(Page);
  expect(await view.findByText("Nie udało się pokazać nakładki")).toBeInTheDocument();
  expect(
    view.getByText(/Nie udało się uruchomić lub zaktualizować okna nakładki/),
  ).toBeInTheDocument();
  expect(view.getByText(reason)).toBeInTheDocument();
  expect(
    view.getByText(/Sesja OCR i lektor działają normalnie; nakładka nie jest warunkiem/),
  ).toBeInTheDocument();
  expect(commands.getOverlayStatus).toHaveBeenCalledOnce();
  expect(commands.stopSession).not.toHaveBeenCalled();

  await fireEvent.click(view.getByRole("button", { name: "Ponów próbę" }));
  await waitFor(() => expect(commands.toggleOverlay).toHaveBeenCalledOnce());
  await waitFor(() =>
    expect(view.queryByText("Nie udało się pokazać nakładki")).not.toBeInTheDocument(),
  );
  expect(commands.stopSession).not.toHaveBeenCalled();
});

test("monitor-source recovery stops the active session and opens the portal picker", async () => {
  vi.mocked(commands.getOverlayStatus).mockResolvedValue({
    state: "failed",
    reason:
      "the desktop portal does not expose a global position for a selected window; choose a monitor source for the external overlay",
    recovery: "select_monitor_source",
  });
  vi.mocked(commands.stopSession).mockImplementation(async () => {
    sessionStore.status = "Idle";
    return null;
  });

  const view = render(Page);
  expect(
    await view.findByText("Nakładka nie może zostać umieszczona nad tym źródłem"),
  ).toBeInTheDocument();
  expect(view.getByText(/Zatrzymanie sesji nastąpi tylko po kliknięciu akcji/)).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Zatrzymaj sesję i wybierz monitor" }));
  await waitFor(() => expect(commands.stopSession).toHaveBeenCalledOnce());
  await waitFor(() => expect(commands.selectPortalCaptureTarget).toHaveBeenCalledOnce());
  expect(await view.findByRole("button", { name: "Uruchom sesję" })).toBeInTheDocument();
});

test("a live overlay failure event reaches the active session without a reload", async () => {
  const view = render(Page);
  await waitFor(() => expect(events.overlayStatusChanged.listen).toHaveBeenCalledOnce());
  await waitFor(() => expect(overlayStatusStore.loaded).toBe(true));
  expect(view.queryByText("Nie udało się pokazać nakładki")).toBeNull();

  vi.mocked(events.overlayStatusChanged.listen).mock.calls[0][0]({
    payload: {
      state: "failed",
      reason: "the overlay thread did not acknowledge the command in time",
      recovery: "retry",
    },
  } as never);
  expect(await view.findByText("Nie udało się pokazać nakładki")).toBeInTheDocument();
  expect(
    view.getByText(/the overlay thread did not acknowledge the command in time/),
  ).toBeInTheDocument();

  vi.mocked(events.overlayStatusChanged.listen).mock.calls[0][0]({
    payload: { state: "visible", reason: null, recovery: null },
  } as never);
  await waitFor(() =>
    expect(view.queryByText("Nie udało się pokazać nakładki")).not.toBeInTheDocument(),
  );
});

test("unavailable overlay keeps its reason visible without offering an overlay action", async () => {
  vi.mocked(commands.getOverlayStatus).mockResolvedValue({
    state: "unavailable",
    reason: "the external overlay is not available in this session",
    recovery: null,
  });

  const view = render(Page);
  expect(await view.findByText("Nakładka nie jest dostępna w tej sesji")).toBeInTheDocument();
  expect(
    view.getByText("the external overlay is not available in this session"),
  ).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Odśwież stan" })).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Ponów próbę" })).toBeNull();
  expect(view.queryByRole("button", { name: /wybierz monitor/ })).toBeNull();
  expect(commands.stopSession).not.toHaveBeenCalled();
});
