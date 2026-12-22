import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import Page from "../../src/routes/session/+page.svelte";
import {
  commands,
  events,
  type CaptureTarget,
  type PlatformCapabilities,
  type VoicePack_Serialize,
} from "#lib/bindings.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { overlayStatusStore } from "#lib/stores/overlay-status.svelte.ts";
import { page } from "$app/state";
import { allSettings } from "./settings-fixture";
import {
  clearPlatform,
  linuxCapabilities,
  usePlatform,
  windowsCapabilities,
} from "./platform-fixture";
import { deferred } from "./deferred";

vi.mock("$app/state", () => ({ page: { state: {} } }));

const portalTarget: CaptureTarget = { kind: "portal", id: "portal-1", name: "Okno gry" };
const dualPack = {
  id: "dual",
  name: "Dual pack",
  preset: {},
  plugin: {},
} as VoicePack_Serialize;
const hookPack = {
  id: "hook",
  name: "Hook pack",
  preset: null,
  plugin: {},
} as VoicePack_Serialize;
const ocrPack = {
  id: "ocr",
  name: "OCR pack",
  preset: {},
  plugin: null,
} as VoicePack_Serialize;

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
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  sessionStore.status = "Idle";
  sessionStore.voicePackId = null;
  sessionStore.source = null;
  sessionStore.lines = [];
  sessionStore.portalRelease = null;
  sessionStore.releasedPortalTargets = new Set();
  vi.spyOn(sessionStore, "hydrate").mockResolvedValue();
  vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(vi.fn());
  page.state = {};
  vi.spyOn(commands, "getPlatformCapabilities").mockResolvedValue(windowsCapabilities());
  vi.spyOn(commands, "listVoicePacks").mockResolvedValue([dualPack, hookPack, ocrPack]);
  vi.spyOn(commands, "listLibrary").mockResolvedValue([]);
  vi.spyOn(commands, "listMonitors").mockResolvedValue([
    { id: 1, name: "Primary", width: 1920, height: 1080, is_primary: true },
  ]);
  vi.spyOn(commands, "listWindows").mockResolvedValue([]);
  vi.spyOn(commands, "getVoicePackLanguages").mockResolvedValue([]);
  vi.spyOn(commands, "selectPortalCaptureTarget").mockResolvedValue(portalTarget);
  vi.spyOn(commands, "closePortalCaptureTarget").mockResolvedValue(null);
  vi.spyOn(commands, "getCaptureTargetInfo").mockResolvedValue({
    target: portalTarget,
    width: 1280,
    height: 720,
  });
  vi.spyOn(commands, "captureTargetThumbnails").mockImplementation(async (targets) => ({
    results: targets.map((target) => ({
      target,
      data_url: "data:image/jpeg;base64,AA==",
      error: null,
    })),
  }));
  vi.spyOn(commands, "startSession").mockResolvedValue(null);
  vi.spyOn(commands, "stopSession").mockResolvedValue(null);
  vi.spyOn(events.overlayStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getOverlayStatus").mockResolvedValue({
    state: "idle",
    reason: null,
    recovery: null,
  });
});
afterEach(() => vi.unstubAllGlobals());

async function selectPack(name: string): Promise<void> {
  await fireEvent.click(await screen.findByRole("option", { name }));
}

function releasePortal(id: string, error: string | null = null): void {
  sessionStore.recordPortalRelease({ id, error });
}

test("Windows keeps direct capture and the HOOK source toggle", async () => {
  usePlatform(windowsCapabilities());
  const view = render(Page);
  await selectPack("Dual pack");
  expect(view.getByRole("button", { name: "OCR" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "HOOK" })).toBeInTheDocument();
  // Direct capture picks the window as part of Start, so Start is ready with a pack.
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled();
  expect(view.queryByRole("button", { name: /Wybierz źródło ekranu/ })).toBeNull();
  expect(view.queryByText("Nakładka zewnętrzna nie będzie dostępna w tej sesji")).toBeNull();
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  await waitFor(() => expect(commands.listMonitors).toHaveBeenCalled());
  expect(commands.selectPortalCaptureTarget).not.toHaveBeenCalled();
});

test("Linux selects a portal source, starts OCR and explains that HOOK is unavailable", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await selectPack("Dual pack");

  expect(view.queryByRole("button", { name: "HOOK" })).toBeNull();
  expect(
    view.getByText("HOOK nie jest dostępny na tej platformie. Ten voicepack uruchomi się z OCR."),
  ).toBeInTheDocument();
  expect(view.getByText("Nakładka zewnętrzna nie będzie dostępna w tej sesji")).toBeInTheDocument();
  expect(
    view.getByText(/Ta sesja Wayland nie udostępnia osiągalnego ekranu XWayland/),
  ).toBeInTheDocument();
  expect(view.queryByRole("button", { name: "Wybierz okno" })).toBeNull();
  expect(commands.listMonitors).not.toHaveBeenCalled();

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await waitFor(() => expect(commands.selectPortalCaptureTarget).toHaveBeenCalledOnce());
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
  expect(view.getByText("1280×720")).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenCalledWith("dual", "Ocr", portalTarget, null);
});

test("a HOOK-only pack cannot start on Linux even after a source is selected", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await selectPack("Hook pack");

  expect(view.getByRole("alert")).toHaveTextContent("Ten voicepack działa tylko przez HOOK");
  expect(view.getByRole("alert")).toHaveTextContent("Linux obsługuje wyłącznie OCR");
  const start = view.getByRole("button", { name: "Uruchom sesję" });
  expect(start).toBeDisabled();
  expect(start).toHaveAttribute("data-tooltip", expect.stringContaining("HOOK"));

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await waitFor(() => expect(commands.selectPortalCaptureTarget).toHaveBeenCalledOnce());
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
  expect(commands.startSession).not.toHaveBeenCalled();
});

test("a persisted HOOK source falls back to OCR for a dual-mode pack on Linux", async () => {
  page.state = { voicePackId: "dual", source: "Hook" };
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await view.findByRole("listbox", { name: "Zainstalowane voicepacki" });

  expect(view.queryByRole("button", { name: "HOOK" })).toBeNull();
  expect(
    view.getByText("HOOK nie jest dostępny na tej platformie. Ten voicepack uruchomi się z OCR."),
  ).toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await waitFor(() => expect(commands.selectPortalCaptureTarget).toHaveBeenCalledOnce());
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenCalledWith("dual", "Ocr", portalTarget, null);
});

test("a persisted HOOK source on a HOOK-only pack stays blocked on Linux", async () => {
  page.state = { voicePackId: "hook", source: "Hook" };
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await view.findByRole("listbox", { name: "Zainstalowane voicepacki" });
  expect(view.getByRole("alert")).toHaveTextContent("Ten voicepack działa tylko przez HOOK");
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
});

test("capability loading and failure block target selection until retry succeeds", async () => {
  clearPlatform();
  const report = deferred<PlatformCapabilities>();
  vi.mocked(commands.getPlatformCapabilities).mockReturnValueOnce(report.promise);
  const view = render(Page);
  await selectPack("Dual pack");

  expect(view.getByRole("status")).toHaveTextContent("Sprawdzanie możliwości platformy…");
  expect(view.queryByRole("button", { name: /Wybierz źródło ekranu/ })).toBeNull();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();

  report.reject("portal service unavailable");
  expect(await view.findByRole("alert")).toHaveTextContent(
    "Nie udało się odczytać możliwości tej platformy",
  );
  expect(view.queryByRole("button", { name: /Wybierz źródło ekranu/ })).toBeNull();

  vi.mocked(commands.getPlatformCapabilities).mockResolvedValueOnce(linuxCapabilities());
  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  expect(await view.findByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
});

test("leaving idle setup releases the selected portal source", async () => {
  usePlatform(linuxCapabilities());
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  expect(await view.findByRole("img", { name: "Okno gry" })).toBeInTheDocument();

  view.unmount();
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-1"));
  expect(close).toHaveBeenCalledOnce();
});

test("a session that is still starting keeps its portal source through setup teardown", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<null>();
  vi.mocked(commands.startSession).mockReturnValue(pending.promise);
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenCalledOnce();

  view.unmount();
  await Promise.resolve();
  expect(close).not.toHaveBeenCalled();

  pending.resolve(null);
  await pending.promise;
  await Promise.resolve();
  expect(close).not.toHaveBeenCalled();
});

test("leaving setup while settings save releases the idle portal and cancels start", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<boolean>();
  const flush = vi.spyOn(settingsStore, "flushSystem").mockReturnValueOnce(pending.promise);
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(flush).toHaveBeenCalledOnce();

  view.unmount();
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-1"));

  pending.resolve(true);
  await pending.promise;
  expect(commands.startSession).not.toHaveBeenCalled();
  expect(close).toHaveBeenCalledOnce();
});

test("a failed start after teardown releases the abandoned portal source", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<null>();
  vi.mocked(commands.startSession).mockReturnValue(pending.promise);
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));

  view.unmount();
  expect(close).not.toHaveBeenCalled();

  pending.reject("Game closed");
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-1"));
  expect(close).toHaveBeenCalledOnce();
});

test("a reported native release is not closed again after setup is left", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<null>();
  vi.mocked(commands.startSession).mockReturnValue(pending.promise);
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));

  view.unmount();
  // The native rollback owns and reports the consumed handle before the command
  // rejects. Setup teardown must not issue a second close for it.
  releasePortal("portal-1");
  pending.reject("Game closed");
  await pending.promise.catch(() => {});
  await Promise.resolve();
  expect(close).not.toHaveBeenCalled();
});

test("a stale failed-start cleanup cannot invalidate a newer selection", async () => {
  usePlatform(linuxCapabilities());
  const oldPending = deferred<null>();
  const newTarget: CaptureTarget = { kind: "portal", id: "portal-new", name: "Nowe okno" };
  vi.mocked(commands.selectPortalCaptureTarget)
    .mockResolvedValueOnce(portalTarget)
    .mockResolvedValueOnce(newTarget);
  vi.mocked(commands.startSession).mockReturnValueOnce(oldPending.promise);
  const close = vi.mocked(commands.closePortalCaptureTarget);

  const oldView = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(oldView.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await oldView.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(oldView.getByRole("button", { name: "Uruchom sesję" }));
  oldView.unmount();

  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  expect(await view.findByRole("img", { name: "Nowe okno" })).toBeInTheDocument();

  // Rejected before consumption, so the old idle handle still needs cleanup.
  // The ID-specific close may remove portal-1 only; the newer portal-new stays.
  oldPending.reject("another session is already running");
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-1"));
  expect(close).not.toHaveBeenCalledWith("portal-new");
  expect(view.getByRole("img", { name: "Nowe okno" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled();

  // A late release for the old handle must not clear the new selection either.
  releasePortal("portal-1");
  await Promise.resolve();
  expect(view.getByRole("img", { name: "Nowe okno" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled();

  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenLastCalledWith("dual", "Ocr", newTarget, null);
});

test("an accepted start relinquishes the setup target and a later stop requires a fresh selection", async () => {
  usePlatform(linuxCapabilities());
  const secondTarget: CaptureTarget = { kind: "portal", id: "portal-2", name: "Nowe okno" };
  vi.mocked(commands.selectPortalCaptureTarget)
    .mockResolvedValueOnce(portalTarget)
    .mockResolvedValueOnce(secondTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  await waitFor(() => expect(commands.startSession).toHaveBeenCalledOnce());
  // The native lifecycle owns the consumed handle as soon as the command
  // resolves; the setup must not keep offering it as a startable target.
  expect(await view.findByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();

  // Even without a release event, returning from the session leaves no closed
  // handle enabled; a fresh portal selection is required.
  sessionStore.status = "Listening";
  await waitFor(() =>
    expect(view.queryByRole("button", { name: "Uruchom sesję" })).not.toBeInTheDocument(),
  );
  sessionStore.status = "Stopped";
  expect(await view.findByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();

  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  expect(await view.findByRole("img", { name: "Nowe okno" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled();
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenLastCalledWith("dual", "Ocr", secondTarget, null);
});

test("a stale start completion cannot clear a target replaced while it was pending", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<null>();
  const newTarget: CaptureTarget = { kind: "portal", id: "portal-new", name: "Nowe okno" };
  vi.mocked(commands.startSession).mockReturnValueOnce(pending.promise);
  vi.mocked(commands.selectPortalCaptureTarget)
    .mockResolvedValueOnce(portalTarget)
    .mockResolvedValueOnce(newTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));

  await fireEvent.click(view.getByRole("button", { name: "Zmień źródło" }));
  expect(await view.findByRole("img", { name: "Nowe okno" })).toBeInTheDocument();

  // The old accepted start still owns portal-1, but its late completion must
  // not erase the user's newer portal-new selection.
  pending.resolve(null);
  await waitFor(() => expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled());
  expect(view.getByRole("img", { name: "Nowe okno" })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();

  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));
  expect(commands.startSession).toHaveBeenLastCalledWith("dual", "Ocr", newTarget, null);
});

test("native stop invalidates the consumed portal target", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  sessionStore.status = "Listening";
  await waitFor(() =>
    expect(view.queryByRole("button", { name: "Uruchom sesję" })).not.toBeInTheDocument(),
  );

  // The native tray/Home/stop teardown closes the exact consumed handle and
  // reports it after OCR has stopped.
  releasePortal("portal-1");
  sessionStore.status = "Stopped";

  expect(await view.findByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
});

test("a failed start invalidates the portal target the backend released", async () => {
  usePlatform(linuxCapabilities());
  const pending = deferred<null>();
  vi.mocked(commands.startSession).mockReturnValue(pending.promise);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });
  await fireEvent.click(view.getByRole("button", { name: "Uruchom sesję" }));

  // The backend releases the consumed handle before rejecting the command, so
  // the restored setup must require a fresh portal selection.
  releasePortal("portal-1");
  pending.reject("Game closed");

  expect(await view.findByRole("alert")).toHaveTextContent("Game closed");
  expect(view.getByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
});

test("a stale release burst still invalidates the matching older handle", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  // A failed start can release portal-1 and a following teardown can release
  // another handle before the page reacts. The older event must not be lost.
  releasePortal("portal-1");
  releasePortal("portal-2");
  expect(await view.findByRole("button", { name: /Wybierz źródło ekranu/ })).toBeInTheDocument();
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
});

test("a release for a different portal handle keeps the current selection", async () => {
  usePlatform(linuxCapabilities());
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  releasePortal("portal-other");
  await Promise.resolve();
  expect(view.getByRole("img", { name: "Okno gry" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeEnabled();
});

test("remounting after a native stop requires a fresh portal selection", async () => {
  usePlatform(linuxCapabilities());
  const first = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(first.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await first.findByRole("img", { name: "Okno gry" });

  sessionStore.status = "Listening";
  await waitFor(() =>
    expect(first.queryByRole("button", { name: "Uruchom sesję" })).not.toBeInTheDocument(),
  );
  first.unmount();

  // Native teardown happens while the setup page is gone. The store keeps the
  // exact released handle; the remounted page must not resurrect it.
  releasePortal("portal-1");
  sessionStore.status = "Stopped";
  const view = render(Page);
  await view.findByRole("listbox", { name: "Zainstalowane voicepacki" });
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
  expect(view.getByRole("button", { name: "Uruchom sesję" })).toBeDisabled();
  expect(view.getByText("Wybierz źródło ekranu, aby rozpocząć")).toBeInTheDocument();
});

test("leaving setup during an active session keeps its portal source", async () => {
  usePlatform(linuxCapabilities());
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  sessionStore.status = "Listening";
  await waitFor(() =>
    expect(view.queryByRole("button", { name: "Uruchom sesję" })).not.toBeInTheDocument(),
  );
  view.unmount();
  await Promise.resolve();
  expect(close).not.toHaveBeenCalled();
});

test("a capability change releases an idle portal target it invalidates", async () => {
  usePlatform(linuxCapabilities());
  const close = vi.mocked(commands.closePortalCaptureTarget);
  const view = render(Page);
  await selectPack("Dual pack");
  await fireEvent.click(view.getByRole("button", { name: /Wybierz źródło ekranu/ }));
  await view.findByRole("img", { name: "Okno gry" });

  usePlatform(windowsCapabilities());
  await waitFor(() => expect(close).toHaveBeenCalledWith("portal-1"));
  expect(view.queryByRole("img", { name: "Okno gry" })).not.toBeInTheDocument();
});
