import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { get } from "svelte/store";
import Palette from "#lib/components/launcher/command-palette.svelte";
import Nav from "#lib/components/top-nav.svelte";
import Status from "#lib/components/status-bar.svelte";
import { commandPaletteOpen } from "#lib/stores/ui-overlay.svelte.ts";
import { recent } from "#lib/stores/recent.svelte.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";
import { sessionStore } from "#lib/stores/session.svelte.ts";
import { discoverStore as libraryStore, myLibraryStore } from "#lib/stores/library.svelte.ts";
import { voicePackDetailsStore } from "#lib/stores/voice-pack-details.svelte.ts";
import { allSettings } from "./settings-fixture";
import { catalogItem } from "./catalog-fixture";
import { ROUTES } from "#lib/routes.ts";
import { goto } from "$app/navigation";
import { page } from "$app/state";
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({ page: { url: new URL("https://app.test/session") } }));
beforeEach(() => {
  commandPaletteOpen.set(false);
  recent.clear();
  sessionStore.status = "Idle";
  settingsStore.state = allSettings();
  settingsStore.loaded = true;
  Element.prototype.scrollIntoView = vi.fn();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
      unobserve() {}
    },
  );
  libraryStore.progress = {};
  voicePackDetailsStore.progress = {};
  libraryStore.items = [];
  myLibraryStore.progress = {};
  myLibraryStore.items = [];
});
afterEach(() => vi.unstubAllGlobals());
test.each([
  ["Biblioteka", ROUTES.library],
  ["Repozytoria", ROUTES.repositories],
  ["Nowa sesja", ROUTES.session],
  ["Ustawienia", ROUTES.settingsSystem],
  ["Dodaj repozytorium", ROUTES.repositoriesAdd],
  ["Odśwież wszystkie repozytoria", ROUTES.repositories],
  ["Importuj paczkę ZIP", ROUTES.sessionImport],
  ["Pobierz voicepack offline", ROUTES.libraryFilterInstalled],
  ["Przejdź do Ustawień systemowych", ROUTES.settingsSystem],
])("command palette routes %s to the registry path", async (label, route) => {
  const view = render(Palette);
  await fireEvent.keyDown(document, { key: "k", ctrlKey: true });
  expect(view.getByRole("dialog", { name: "Paleta poleceń" })).toBeInTheDocument();
  await fireEvent.click(view.getByRole("option", { name: new RegExp(`^${label}`) }));
  expect(goto).toHaveBeenCalledWith(route);
  expect(view.queryByRole("dialog")).not.toBeInTheDocument();
});
test("palette filters by keywords, handles empty results, keyboard navigation and recent packs", async () => {
  recent.push({ kind: "voice-pack", id: "pack", name: "Recent pack", gameId: "game" });
  sessionStore.status = "Listening";
  const view = render(Palette);
  commandPaletteOpen.set(true);
  await tick();
  expect(view.getByRole("option", { name: /Recent pack/ })).toBeInTheDocument();
  expect(view.getByRole("option", { name: /Sesja aktywna/ })).toBeInTheDocument();
  const input = view.getByRole("textbox");
  await fireEvent.input(input, { target: { value: "unfindable" } });
  expect(view.getByText(/Brak wyników/)).toBeInTheDocument();
  await fireEvent.keyDown(window, { key: "Enter" });
  expect(goto).not.toHaveBeenCalled();
  await fireEvent.input(input, { target: { value: "prefs" } });
  await fireEvent.keyDown(window, { key: "ArrowDown" });
  await fireEvent.keyDown(window, { key: "ArrowUp" });
  await fireEvent.keyDown(window, { key: "Enter" });
  expect(goto).toHaveBeenCalledWith(ROUTES.settingsSystem);
  await fireEvent.keyDown(document, { key: "k", metaKey: true });
  await fireEvent.keyDown(document, { key: "Escape" });
  expect(get(commandPaletteOpen)).toBe(false);
});
test.each([
  [ROUTES.session, "Sesja"],
  [ROUTES.libraryAvailable, "Biblioteka"],
  [ROUTES.libraryPackSettingsSound("pack"), "Sesja"],
  [ROUTES.libraryPackRoi("pack"), "Sesja"],
  [ROUTES.repositories, "Ustawienia"],
  [ROUTES.settingsSound, "Ustawienia"],
  [ROUTES.info, "Informacje"],
  [ROUTES.developerPackBuilder, "Programista"],
])("navigation marks %s active and gates developer access", async (route, label) => {
  page.url = new URL(route, "https://app.test") as typeof page.url;
  settingsStore.state!.developer.developer_mode = true;
  const view = render(Nav);
  expect(view.getByRole("link", { name: label })).toHaveAttribute("aria-current", "page");
  settingsStore.state!.developer.developer_mode = false;
  await tick();
  expect(view.queryByRole("link", { name: "Programista" })).not.toBeInTheDocument();
});
test("status bar reports session status and download progress", async () => {
  const view = render(Status);
  expect(view.queryByRole("button")).not.toBeInTheDocument();
  for (const [status, label] of [
    ["Idle", "Brak sesji"],
    ["LoadingVoicePack", "Ładowanie voicepacka…"],
    ["InitializingAudio", "Inicjalizacja audio…"],
    ["Listening", "Nasłuchiwanie"],
    ["Stopped", "Brak sesji"],
  ] as const) {
    sessionStore.status = status;
    await tick();
    expect(view.getByText(label)).toBeInTheDocument();
  }
  sessionStore.status = { Failed: { reason: "Audio failed" } };
  await tick();
  expect(view.getByText("Błąd: Audio failed")).toBeInTheDocument();
  libraryStore.items = [catalogItem()];
  libraryStore.progress = {
    "repo:entry": { downloaded: 1024, total: 2048, startedAt: 0, updatedAt: 1000 },
  };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
  expect(view.getByText("Test pack")).toBeInTheDocument();
  libraryStore.progress = {};
  libraryStore.items = [];
  // An update started from "Moja Biblioteka" downloads through that tab's store.
  myLibraryStore.items = [catalogItem({ name: "Installed pack" })];
  myLibraryStore.progress = {
    "repo:entry": { downloaded: 512, total: 2048, startedAt: 0, updatedAt: 1000 },
  };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "25");
  expect(view.getByText("Installed pack")).toBeInTheDocument();
  myLibraryStore.progress = {};
  voicePackDetailsStore.progress = {
    "other:id": { downloaded: 5, total: 10, startedAt: 0, updatedAt: 0 },
  };
  await tick();
  expect(view.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
});
