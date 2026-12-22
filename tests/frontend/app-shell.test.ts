import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick, createRawSnippet } from "svelte";
import Layout from "../../src/routes/+layout.svelte";
import Info from "../../src/routes/info/+page.svelte";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { allSettings } from "./settings-fixture";
import { usePlatform } from "./platform-fixture";
import { appUpdateStatus } from "./app-update-fixture";
import { commands, events } from "#lib/bindings.ts";
import { appUpdateStore } from "#lib/stores/app-update.svelte.ts";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { goto } from "$app/navigation";
import { warning, toasts } from "#lib/stores/toast.svelte.ts";
import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";
const svelteNavigation = vi.hoisted(() => ({ afterNavigate: vi.fn() }));
vi.mock("$app/state", () => ({ page: { url: new URL("https://app.test/session") } }));
vi.mock("$app/navigation", () => ({
  goto: vi.fn(),
  afterNavigate: (callback: unknown) => svelteNavigation.afterNavigate(callback),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: vi.fn() }));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: vi.fn().mockResolvedValue("2.0.0") }));
const native = {
  show: vi.fn(),
  setFocus: vi.fn(),
  isMaximized: vi.fn(),
  onResized: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  close: vi.fn(),
};
beforeEach(() => {
  usePlatform();
  localStorage.setItem("gamereader.onboarding.done", "1");
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  toasts.clear();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal(
    "matchMedia",
    vi
      .fn()
      .mockReturnValue({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }),
  );
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.mocked(getCurrentWindow).mockReturnValue(native as never);
  for (const action of Object.values(native)) action.mockResolvedValue(undefined);
  native.isMaximized.mockResolvedValue(false);
  native.onResized.mockResolvedValue(vi.fn());
  vi.spyOn(commands, "playSfx").mockResolvedValue();
  vi.spyOn(commands, "logEvent").mockResolvedValue();
  vi.spyOn(commands, "mainWindowRouteReached").mockResolvedValue(undefined);
  vi.spyOn(events.navigateRequested, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(events.appUpdateStatusChanged, "listen").mockResolvedValue(vi.fn());
  vi.spyOn(commands, "getAppUpdateStatus").mockResolvedValue(appUpdateStatus({ state: "idle" }));
  vi.mocked(goto).mockResolvedValue(undefined);
});
afterEach(() => vi.unstubAllGlobals());
test("shell reveals mounted route DOM, navigates tray requests and cleans native subscriptions", async () => {
  native.show.mockImplementation(async () => {
    expect(document.querySelector("main")).toHaveTextContent("Mounted route");
  });
  const children = createRawSnippet(() => ({ render: () => "<p>Mounted route</p>" }));
  const view = render(Layout, { children });
  await waitFor(() => expect(native.setFocus).toHaveBeenCalledOnce());
  expect(native.show).toHaveBeenCalledOnce();
  expect(view.getByText("v2.0.0")).toBeInTheDocument();
  expect(document.documentElement.style.getPropertyValue("--ui-scale")).toBe("1");
  vi.mocked(events.navigateRequested.listen).mock.calls[0][0]({
    payload: { route: "/library", request_id: 7 },
  } as never);
  expect(goto).toHaveBeenCalledWith("/library");

  // The request's completion carries its id; a later ordinary user route does
  // not, but must still be reported as the newest restore target.
  const afterNavigate = svelteNavigation.afterNavigate.mock.calls[0][0];
  afterNavigate({ type: "goto", to: { url: new URL("https://app.test/library") } });
  await waitFor(() => expect(commands.mainWindowRouteReached).toHaveBeenCalledWith("/library", 7));
  afterNavigate({
    type: "link",
    to: { url: new URL("https://app.test/settings/system?tab=audio") },
  });
  await waitFor(() =>
    expect(commands.mainWindowRouteReached).toHaveBeenLastCalledWith(
      "/settings/system?tab=audio",
      null,
    ),
  );

  await fireEvent.click(view.getByRole("button", { name: "Minimalizuj" }));
  await waitFor(() => expect(native.minimize).toHaveBeenCalledOnce());
  await fireEvent.click(view.getByRole("button", { name: "Maksymalizuj" }));
  await waitFor(() => expect(native.toggleMaximize).toHaveBeenCalledOnce());
  native.isMaximized.mockResolvedValue(true);
  await native.onResized.mock.calls[0][0]();
  await tick();
  expect(view.getByRole("button", { name: "Przywróć" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Zamknij" }));
  await waitFor(() => expect(native.close).toHaveBeenCalledOnce());
  const stop = await vi.mocked(events.navigateRequested.listen).mock.results[0].value;
  view.unmount();
  await tick();
  expect(stop).toHaveBeenCalledOnce();
});
test("shell debounces click audio, plays toast alerts and handles reveal failures", async () => {
  native.show.mockRejectedValue("Window gone");
  const view = render(Layout);
  await waitFor(() => expect(commands.logEvent).toHaveBeenCalled());
  await fireEvent.pointerDown(view.getByRole("button", { name: "Minimalizuj" }));
  await fireEvent.pointerDown(view.getByRole("button", { name: "Maksymalizuj" }));
  expect(vi.mocked(commands.playSfx).mock.calls.filter(([name]) => name === "clik")).toHaveLength(
    1,
  );
  warning("Attention", "Something happened");
  await tick();
  expect(commands.playSfx).toHaveBeenCalledWith("error");
  const context = new MouseEvent("contextmenu", { cancelable: true });
  document.dispatchEvent(context);
  expect(context.defaultPrevented).toBe(true);
});
test("information page exposes community links, guide replay and expandable documentation", async () => {
  const view = render(Info);
  expect(view.getByRole("heading", { name: "Twórcy" })).toBeInTheDocument();
  expect(view.getAllByRole("link").length).toBeGreaterThan(3);
  await fireEvent.click(view.getByRole("button", { name: /Przewodnik po aplikacji/ }));
  expect(onboardingStore.consume()).toBe(true);
  const documentation = view.getByRole("button", { name: /Oświadczenie/ });
  await fireEvent.click(documentation);
  expect(view.getByText("DOKUMENTACJA PRAWNO-TECHNICZNA")).toBeInTheDocument();
  await fireEvent.click(documentation);
  expect(view.queryByText("DOKUMENTACJA PRAWNO-TECHNICZNA")).not.toBeInTheDocument();
});

test("shell reports the initial route and settles a failed tray navigation", async () => {
  const view = render(Layout);
  await waitFor(() => expect(svelteNavigation.afterNavigate).toHaveBeenCalled());
  const afterNavigate = svelteNavigation.afterNavigate.mock.calls[0][0];
  afterNavigate({ type: "enter", to: { url: new URL("https://app.test/session") } });
  await waitFor(() =>
    expect(commands.mainWindowRouteReached).toHaveBeenCalledWith("/session", null),
  );

  vi.mocked(goto).mockRejectedValueOnce(new Error("navigation failed"));
  vi.mocked(events.navigateRequested.listen).mock.calls[0][0]({
    payload: { route: "/missing", request_id: 9 },
  } as never);
  const current = `${window.location.pathname}${window.location.search}`;
  await waitFor(() => expect(commands.mainWindowRouteReached).toHaveBeenLastCalledWith(current, 9));
  view.unmount();
});

test("the title bar keeps its controls when the update button goes away", async () => {
  const view = render(Layout);
  appUpdateStore.status = appUpdateStatus({
    state: "available",
    update: { version: "2.2.0", notes: null },
  });
  await fireEvent.click(await view.findByRole("button", { name: "Dostępna wersja 2.2.0" }));
  expect(view.getByRole("dialog").parentElement).toBe(document.body);
  appUpdateStore.status = appUpdateStatus({ state: "up_to_date" });
  await waitFor(() => expect(view.queryByRole("button", { name: /Dostępna wersja/ })).toBeNull());
  expect(view.queryByRole("dialog")).toBeNull();
  expect(view.getByRole("button", { name: "Wesprzyj nas" })).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Zamknij" })).toBeInTheDocument();
});
