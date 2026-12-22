import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { get } from "svelte/store";
import Card from "#lib/components/library/voice-pack-card.svelte";
import Details from "#lib/components/library/game-detail-panel.svelte";
import Available from "../../src/routes/library/available/+page.svelte";
import { discoverStore, myLibraryStore } from "#lib/stores/library.svelte.ts";
import { recent } from "#lib/stores/recent.svelte.ts";
import { goto } from "$app/navigation";
import { catalogItem } from "./catalog-fixture";
import { usePlatform } from "./platform-fixture";
import { ROUTES } from "#lib/routes.ts";
import { commands } from "#lib/bindings.ts";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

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
  for (const store of [discoverStore, myLibraryStore]) {
    store.items = [];
    store.total = 0;
    store.loading = false;
    store.error = null;
    store.nextPageError = null;
    store.resetFilters();
    store.busy = {};
    store.progress = {};
  }
  recent.clear();
});
afterEach(() => vi.unstubAllGlobals());

test.each([
  ["  nieznana gra  ", null, "Brak wyników dla „nieznana gra”", "Wyczyść wyszukiwanie"],
  ["", "repo", "Brak wyników w tym źródle", "Wyczyść filtry"],
  ["gra", "repo", "Brak wyników dla „gra”", "Wyczyść filtry"],
] as const)(
  "Discover explains empty search or source filters (%s, %s)",
  async (query, source, title, action) => {
    discoverStore.search = query;
    if (source) discoverStore.repositoryIds.add(source);
    const view = render(Available);
    expect(view.getByRole("status")).toHaveTextContent(title);
    expect(view.queryByRole("button", { name: "Dodaj repozytorium" })).not.toBeInTheDocument();
    await fireEvent.click(view.getByRole("button", { name: action }));
    expect(discoverStore.search).toBe("");
    expect(discoverStore.repositoryIds.size).toBe(0);
  },
);

test("Discover distinguishes an empty catalog from a failed query and can retry", async () => {
  const query = vi.spyOn(commands, "queryDiscover");
  query
    .mockRejectedValueOnce("offline")
    .mockResolvedValueOnce({ items: [catalogItem()], total: 1 });
  const view = render(Available);
  expect(view.getByRole("heading", { name: "Biblioteka jest pusta" })).toBeVisible();
  await fireEvent.click(view.getByRole("button", { name: "Dodaj repozytorium" }));
  expect(goto).toHaveBeenLastCalledWith(ROUTES.repositoriesAdd);

  await discoverStore.resetAndQuery();
  expect(await view.findByRole("alert")).toHaveTextContent("Nie udało się wczytać voicepacków");
  expect(view.queryByRole("heading", { name: "Biblioteka jest pusta" })).not.toBeInTheDocument();
  await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
  expect(await view.findByRole("button", { name: "Test pack" })).toBeInTheDocument();
  expect(view.queryByRole("alert")).not.toBeInTheDocument();
  query.mockRestore();
});

test("voice pack cards support mouse and keyboard selection and update indicators", async () => {
  const onSelect = vi.fn();
  const view = render(Card, {
    item: catalogItem({ update_available: true }),
    busy: false,
    onSelect,
    onInstall: vi.fn(),
    onUninstall: vi.fn(),
  });
  const card = view.getByRole("button", { name: "Test pack" });
  await fireEvent.click(card);
  await fireEvent.keyDown(card, { key: "Enter" });
  await fireEvent.keyDown(card, { key: " " });
  await fireEvent.keyDown(card, { key: "Escape" });
  expect(onSelect).toHaveBeenCalledTimes(3);
  expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
  await view.rerender({ variant: "compact", selected: true });
  expect(view.queryByRole("heading")).not.toBeInTheDocument();
  expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
});

test.each(["poster", "compact"] as const)(
  "%s cards show installed status and react to installation and removal",
  async (variant) => {
    const item = catalogItem({ installed: false });
    const view = render(Card, {
      item,
      variant,
      showInstalledBadge: true,
      busy: false,
      onSelect: vi.fn(),
      onInstall: vi.fn(),
      onUninstall: vi.fn(),
    });
    expect(view.queryByText("Zainstalowano")).not.toBeInTheDocument();
    await view.rerender({ item: { ...item, installed: true } });
    expect(view.getByText("Zainstalowano")).toBeVisible();
    await view.rerender({ item: { ...item, installed: false } });
    expect(view.queryByText("Zainstalowano")).not.toBeInTheDocument();
    await view.rerender({ item: { ...item, source: "Local", installed: true } });
    expect(view.getByText("Zainstalowano")).toBeVisible();
  },
);

test("new publication badge follows the backend flag and coexists with other indicators", async () => {
  const item = catalogItem({
    is_new: true,
    published_at: "2020-01-01T12:00:00Z",
    installed: true,
    update_available: true,
  });
  const view = render(Card, {
    item,
    showInstalledBadge: true,
    busy: false,
    onSelect: vi.fn(),
    onInstall: vi.fn(),
    onUninstall: vi.fn(),
  });
  expect(view.getByText("Nowość")).toBeInTheDocument();
  expect(view.getByText("Zainstalowano")).toBeVisible();
  expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
  await view.rerender({ variant: "compact" });
  expect(view.getByText("Nowość")).toBeInTheDocument();
  expect(view.getByText("Zainstalowano")).toBeVisible();
  expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
  await view.rerender({ showInstalledBadge: false });
  expect(view.queryByText("Zainstalowano")).not.toBeInTheDocument();
  expect(view.getByText("Nowość")).toBeInTheDocument();
  expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
  await view.rerender({ item: { ...item, is_new: false } });
  expect(view.queryByText("Nowość")).not.toBeInTheDocument();
});

test.each([["Discover", Available, discoverStore, true]] as const)(
  "%s shows installed badges only in Discover",
  async (_name, Component, libraryStore, showBadge) => {
    const item = catalogItem({ installed: true, update_available: true, is_new: true });
    libraryStore.items = [item];
    const view = render(Component);
    expect(!!view.queryByText("Zainstalowano")).toBe(showBadge);
    expect(view.getByText("Nowość")).toBeVisible();
    expect(view.getByLabelText("Dostępna aktualizacja")).toBeInTheDocument();
    expect(item.installed).toBe(true);
    libraryStore.items = [{ ...item, installed: false }];
    await tick();
    expect(view.queryByText("Zainstalowano")).not.toBeInTheDocument();
  },
);

test("download changes the Library action to opening the installed pack in Session", async () => {
  discoverStore.items = [
    catalogItem({
      voice_pack_id: null,
      requirements: [{ name: "Mod", description: "Install first", url: "https://example.com/mod" }],
    }),
  ];
  const install = vi.spyOn(commands, "installVoicePackEntry").mockResolvedValue(null);
  const view = render(Available);
  await fireEvent.click(view.getByRole("button", { name: "Test pack" }));
  expect(view.queryByRole("heading", { name: "Przed uruchomieniem sesji" })).toBeNull();

  await fireEvent.click(view.getByRole("button", { name: "Pobierz" }));
  expect(install).toHaveBeenCalledWith("repo", "entry");
  await fireEvent.click(await view.findByRole("button", { name: "Pokaż paczkę w Sesji" }));
  expect(goto).toHaveBeenLastCalledWith(ROUTES.session, {
    state: { voicePackEntryKey: "repo:entry" },
  });
});

test("an installed pack has one Library action, even when an update is available", async () => {
  const view = render(Details, {
    item: catalogItem({ installed: true, update_available: true, has_plugin: true }),
    store: myLibraryStore,
  });
  const button = view.getByRole("button", { name: "Pokaż paczkę w Sesji" });
  expect(view.getAllByRole("button")).toEqual([button]);
  await fireEvent.click(button);
  expect(goto).toHaveBeenLastCalledWith(ROUTES.session, { state: { voicePackId: "pack" } });
});

test("details handle absent metadata, size units and installation progress", async () => {
  const item = catalogItem({
    file_size_bytes: null,
    installed_version: null,
    author: null,
    tts_engine: null,
    locale: null,
    repository_name: null,
    voice_pack_id: null,
    requirements: [{ name: "Offline mod", description: "Install manually", url: null }],
  });
  const libraryStore = discoverStore;
  const view = render(Details, { item, store: libraryStore });
  expect(view.getByText("Repozytorium")).toBeInTheDocument();
  expect(view.getByText("v2.0.0")).toBeInTheDocument();
  expect(view.queryByRole("button", { name: /Otwórz Offline/ })).toBeNull();
  await view.rerender({
    item: { ...item, file_size_bytes: 1024 ** 2, tts_voice: "Voice", source: "Local" },
  });
  expect(view.getByText("MB")).toBeInTheDocument();
  expect(view.getByText("Lokalne")).toBeInTheDocument();
  expect(view.getByTitle("TTS voice")).toHaveTextContent("Voice");
  await view.rerender({
    item: { ...item, file_size_bytes: 1024 ** 3, installed: true, has_plugin: true },
  });
  expect(view.getByText("GB")).toBeInTheDocument();
  expect(view.getByRole("button", { name: "Pokaż paczkę w Sesji" })).toBeEnabled();
  await view.rerender({ item });
  libraryStore.busy["repo:entry"] = true;
  libraryStore.progress["repo:entry"] = {
    downloaded: 25,
    total: null,
    startedAt: 1,
    updatedAt: 1001,
  };
  await tick();
  expect(view.getByRole("progressbar")).toBeInTheDocument();
  libraryStore.progress["repo:entry"] = {
    downloaded: 100,
    total: 100,
    startedAt: 1,
    updatedAt: 1001,
  };
  await tick();
  expect(view.getByRole("progressbar")).toBeInTheDocument();
  await view.rerender({ item: { ...item, installed: true } });
  expect(view.queryByRole("progressbar")).toBeNull();
});

test.each([["available", Available, discoverStore]] as const)(
  "%s library feed shows loading, empty state and opens pack details inline",
  async (_name, Component, libraryStore) => {
    libraryStore.loading = true;
    const view = render(Component);
    expect(view.getByText("Ładowanie…")).toBeInTheDocument();
    libraryStore.loading = false;
    await tick();
    expect(view.queryByText("Ładowanie…")).not.toBeInTheDocument();
    libraryStore.items = [catalogItem()];
    libraryStore.total = 2;
    await tick();
    await fireEvent.click(view.getByRole("button", { name: "Test pack" }));
    expect(view.getByRole("heading", { level: 1, name: "Test pack" })).toBeInTheDocument();
    expect(get(recent)[0].id).toBe("repo:entry");
    await fireEvent.click(view.getByRole("button", { name: "Test pack" }));
    expect(view.queryByRole("heading", { level: 1, name: "Test pack" })).not.toBeInTheDocument();
    expect(view.queryByRole("button", { name: "Wczytaj więcej" })).not.toBeInTheDocument();
  },
);

test("Discover mounts nearby rows and loads more only as the viewport approaches the end", async () => {
  const packs = Array.from({ length: 96 }, (_, index) =>
    catalogItem({ entry_id: `pack-${index + 1}`, name: `Game ${index + 1}` }),
  );
  const query = vi
    .spyOn(commands, "queryDiscover")
    .mockResolvedValueOnce({ items: packs.slice(0, 60), total: packs.length })
    .mockRejectedValueOnce("offline")
    .mockResolvedValueOnce({ items: packs.slice(60), total: packs.length });
  await discoverStore.resetAndQuery();

  const main = document.createElement("main");
  document.body.append(main);
  Object.defineProperty(main, "clientHeight", { value: 430 });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return new DOMRect(0, this === main ? 0 : -main.scrollTop, 960, 430);
  });
  const view = render(Available, { target: main });
  try {
    expect(view.getByRole("button", { name: "Game 1" })).toBeVisible();
    expect(view.queryByRole("button", { name: "Game 60" })).not.toBeInTheDocument();
    expect(query).toHaveBeenCalledOnce();

    main.scrollTop = 2200;
    await fireEvent.scroll(main);
    expect(await view.findByRole("alert")).toHaveTextContent(
      "Nie udało się wczytać kolejnych voicepacków.",
    );
    expect(query).toHaveBeenCalledTimes(2);
    expect(view.queryByRole("button", { name: "Game 1" })).not.toBeInTheDocument();
    expect(view.getByRole("button", { name: "Game 49" })).toBeVisible();
    expect(view.queryByRole("button", { name: "Wczytaj więcej" })).not.toBeInTheDocument();

    await fireEvent.click(view.getByRole("button", { name: "Spróbuj ponownie" }));
    await waitFor(() => expect(discoverStore.items).toHaveLength(96));
    expect(query).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 60 }));
    expect(view.queryByRole("alert")).not.toBeInTheDocument();
    expect(view.queryByRole("button", { name: "Game 96" })).not.toBeInTheDocument();

    main.scrollTop = 4050;
    await fireEvent.scroll(main);
    expect(await view.findByRole("button", { name: "Game 96" })).toBeVisible();
    expect(query).toHaveBeenCalledTimes(3);
  } finally {
    view.unmount();
    main.remove();
  }
});
