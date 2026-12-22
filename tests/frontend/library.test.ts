import { beforeEach, expect, test, vi } from "vitest";
import { catalogItem } from "./catalog-fixture";
import { deferred } from "./deferred";
import type { CatalogItemView, CatalogPage } from "#lib/bindings.ts";

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
});

async function setup() {
  const stores = await import("#lib/stores/library.svelte.ts");
  const { commands, events } = await import("#lib/bindings.ts");
  vi.spyOn(commands, "queryDiscover").mockResolvedValue({ items: [catalogItem()], total: 1 });
  vi.spyOn(commands, "listLibrary").mockResolvedValue([
    catalogItem({ installed: true, installed_version: "2.0.0" }),
  ]);
  vi.spyOn(commands, "installVoicePackEntry").mockResolvedValue(null);
  vi.spyOn(commands, "uninstallVoicePackEntry").mockResolvedValue(null);
  vi.spyOn(commands, "updateVoicePackEntry").mockResolvedValue(true);
  vi.spyOn(commands, "removeVoicePack").mockResolvedValue(null);
  return {
    store: stores.discoverStore,
    library: stores.myLibraryStore,
    stores,
    commands,
    events,
  };
}

test("discover query sends filters, paginates, and prevents duplicate page loads", async () => {
  const { store, commands } = await setup();
  store.search = " game ";
  store.toggleRepository("repo");
  vi.mocked(commands.queryDiscover).mockResolvedValueOnce({ items: [catalogItem()], total: 2 });
  await store.resetAndQuery();
  expect(commands.queryDiscover).toHaveBeenCalledWith({
    content_type: "VoicePacks",
    search: "game",
    repository_ids: ["repo"],
    offset: 0,
    limit: 60,
    sort: "PublishedAt",
    sort_dir: "Desc",
  });
  expect(commands.listLibrary).not.toHaveBeenCalled();
  expect(store.hasMore).toBe(true);
  const pending = deferred<CatalogPage>();
  vi.mocked(commands.queryDiscover).mockReturnValueOnce(pending.promise);
  const next = store.loadNextPage();
  await store.loadNextPage();
  expect(commands.queryDiscover).toHaveBeenCalledTimes(2);
  expect(commands.queryDiscover).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 1 }));
  pending.resolve({ items: [catalogItem({ entry_id: "second" })], total: 2 });
  await next;
  expect(store.items).toHaveLength(2);
  expect(store.hasMore).toBe(false);
  await store.loadNextPage();
  expect(commands.queryDiscover).toHaveBeenCalledTimes(2);
  store.toggleRepository("repo");
  expect(store.repositoryIds.size).toBe(0);
  store.toggleRepository("repo");
  store.resetFilters();
  expect(store.search).toBe("");
  expect(store.repositoryIds.size).toBe(0);
});

test("my library lists installed packs in one unpaginated read", async () => {
  const { library, commands } = await setup();
  library.search = " game ";
  library.sort = "alphabetical";
  library.toggleRepository("repo");
  await library.resetAndQuery();
  expect(commands.listLibrary).toHaveBeenCalledWith({
    search: "game",
    repository_ids: ["repo"],
    sort: "Title",
    sort_dir: "Asc",
  });
  expect(commands.queryDiscover).not.toHaveBeenCalled();
  expect(library.items).toHaveLength(1);
  expect(library.total).toBe(1);
  expect(library.hasMore).toBe(false);
  await library.loadNextPage();
  expect(commands.listLibrary).toHaveBeenCalledOnce();
});

test("each tab keeps its own filters and items", async () => {
  const { store, library, commands } = await setup();
  library.search = "mine";
  await library.resetAndQuery();
  await store.resetAndQuery();
  expect(store.search).toBe("");
  expect(commands.queryDiscover).toHaveBeenCalledWith(expect.objectContaining({ search: null }));
  expect(library.items[0].installed).toBe(true);
  expect(store.items[0].installed).toBe(false);
});

test("the active store follows the Library route", async () => {
  const { stores } = await setup();
  expect(stores.libraryStoreFor("/library/installed")).toBe(stores.myLibraryStore);
  expect(stores.libraryStoreFor("/library/available")).toBe(stores.discoverStore);
  expect(stores.libraryStoreFor("/library/pack/settings")).toBe(stores.discoverStore);
});

test("alphabetical sorting resets pagination while retaining all filters", async () => {
  const { store, commands } = await setup();
  store.search = " game ";
  store.toggleRepository("repo");
  await store.resetAndQuery();
  store.sort = "alphabetical";
  await store.resetAndQuery();
  expect(commands.queryDiscover).toHaveBeenLastCalledWith(
    expect.objectContaining({
      sort: "Title",
      sort_dir: "Asc",
      offset: 0,
      search: "game",
      repository_ids: ["repo"],
    }),
  );
});

test("a superseded sort response cannot overwrite the current result", async () => {
  const { store, commands } = await setup();
  const old = deferred<CatalogPage>();
  vi.mocked(commands.queryDiscover).mockReturnValueOnce(old.promise);
  const first = store.resetAndQuery();
  store.sort = "alphabetical";
  await store.resetAndQuery();
  old.resolve({ items: [catalogItem({ name: "Stale" })], total: 100 });
  await first;
  expect(store.items[0].name).toBe("Test pack");
  expect(store.total).toBe(1);
  expect(store.loading).toBe(false);
});

test("a superseded library response cannot overwrite the current result", async () => {
  const { library, commands } = await setup();
  const old = deferred<CatalogItemView[]>();
  vi.mocked(commands.listLibrary).mockReturnValueOnce(old.promise);
  const first = library.resetAndQuery();
  await library.resetAndQuery();
  old.resolve([catalogItem({ name: "Stale" }), catalogItem({ name: "Stale 2" })]);
  await first;
  expect(library.items.map((i) => i.name)).toEqual(["Test pack"]);
});

test("catalog failures clear loading and allow a retry", async () => {
  const { store, commands } = await setup();
  vi.mocked(commands.queryDiscover).mockRejectedValueOnce("offline");
  await store.resetAndQuery();
  expect(store.error).toBe("offline");
  expect(store.loading).toBe(false);
  await store.refresh();
  expect(store.error).toBeNull();
  expect(store.items).toHaveLength(1);
  store.total = 2;
  vi.mocked(commands.queryDiscover).mockRejectedValueOnce("page failed");
  await store.loadNextPage();
  expect(store.nextPageError).toBe("page failed");
  expect(store.error).toBeNull();
  expect(store.loading).toBe(false);
});

test("automatic paging waits for new filters and stops if the next page is empty", async () => {
  const { store, commands } = await setup();
  vi.mocked(commands.queryDiscover).mockResolvedValueOnce({ items: [catalogItem()], total: 3 });
  await store.resetAndQuery();
  store.search = "different game";
  await store.loadNextPage();
  expect(commands.queryDiscover).toHaveBeenCalledOnce();

  vi.mocked(commands.queryDiscover)
    .mockResolvedValueOnce({ items: [catalogItem({ name: "Different game" })], total: 3 })
    .mockResolvedValueOnce({ items: [], total: 3 });
  await store.resetAndQuery();
  await store.loadNextPage();
  expect(commands.queryDiscover).toHaveBeenLastCalledWith(
    expect.objectContaining({ search: "different game", offset: 1 }),
  );
  expect(store.hasMore).toBe(false);
  expect(store.items.map((item) => item.name)).toEqual(["Different game"]);
});

test("discover install, update and uninstall patch the row in place", async () => {
  const { store, commands } = await setup();
  const item = catalogItem({ installed_version: null, voice_pack_id: null });
  store.items = [item];
  store.total = 1;
  store.progress["repo:entry"] = { downloaded: 20, total: 100, startedAt: 0, updatedAt: 1000 };
  await store.install(item);
  expect(store.items[0]).toMatchObject({ installed: true, installed_version: "2.0.0" });
  expect(store.progressFor(item)).toBeUndefined();
  expect(store.busy["repo:entry"]).toBe(false);
  await store.uninstall(store.items[0]);
  expect(commands.uninstallVoicePackEntry).toHaveBeenCalledWith("repo", "entry");
  expect(store.items).toHaveLength(1);
  expect(store.total).toBe(1);
  expect(store.items[0]).toMatchObject({
    installed: false,
    installed_version: null,
    update_available: false,
    voice_pack_id: null,
  });
});

test("library update and uninstall keep the installed list consistent", async () => {
  const { library, commands } = await setup();
  const item = catalogItem({ installed: true, update_available: true });
  library.items = [item];
  library.total = 1;
  await library.update(item);
  expect(library.items[0].installed_version).toBe("2.0.0");
  expect(library.items[0].update_available).toBe(false);
  vi.mocked(commands.updateVoicePackEntry).mockResolvedValue(false);
  await library.update(item);
  expect(library.error).toBeNull();
  // A repository install goes through the ledger even when its catalog
  // entry is gone upstream.
  await library.uninstall(item);
  expect(commands.uninstallVoicePackEntry).toHaveBeenCalledWith("repo", "entry");
  expect(commands.removeVoicePack).not.toHaveBeenCalled();
  expect(library.items).toEqual([]);
  expect(library.total).toBe(0);
});

test("local removals delete the row, and items without repository identity cannot install", async () => {
  const { library, commands } = await setup();
  const local = catalogItem({ source: "Local", repository_id: null, entry_id: null });
  library.items = [local];
  library.total = 1;
  await library.install(local);
  await library.update(local);
  expect(commands.installVoicePackEntry).not.toHaveBeenCalled();
  expect(commands.updateVoicePackEntry).not.toHaveBeenCalled();
  await library.uninstall(local);
  expect(commands.removeVoicePack).toHaveBeenCalledWith("pack");
  expect(library.items).toEqual([]);
  await library.uninstall(
    catalogItem({ repository_id: null, entry_id: null, voice_pack_id: null }),
  );
  expect(commands.uninstallVoicePackEntry).not.toHaveBeenCalled();
  expect(commands.removeVoicePack).toHaveBeenCalledOnce();
});

test.each(["install", "uninstall", "update"] as const)(
  "%s failure retains the catalog row and releases busy state",
  async (operation) => {
    const { store, commands } = await setup();
    const item = catalogItem();
    store.items = [item];
    const command =
      operation === "install"
        ? commands.installVoicePackEntry
        : operation === "uninstall"
          ? commands.uninstallVoicePackEntry
          : commands.updateVoicePackEntry;
    vi.mocked(command).mockRejectedValue("checksum mismatch");
    await store[operation](item);
    expect(store.error).toContain("Suma kontrolna");
    expect(store.busy["repo:entry"]).toBe(false);
    expect(store.items).toEqual([item]);
  },
);

test("download listener ignores unrelated progress and preserves the start time", async () => {
  const { store, events } = await setup();
  const stop = vi.fn();
  const listen = vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(stop);
  await store.startProgressListener();
  await store.startProgressListener();
  expect(listen).toHaveBeenCalledOnce();
  const send = (downloaded: number) =>
    listen.mock.calls[0][0]({
      payload: { repository_id: "repo", entry_id: "entry", downloaded, total: 100 },
    } as never);
  send(10);
  expect(store.progressFor(catalogItem())).toBeUndefined();
  store.busy["repo:entry"] = true;
  send(20);
  const started = store.progressFor(catalogItem())!.startedAt;
  vi.advanceTimersByTime(1000);
  send(40);
  expect(store.progressFor(catalogItem())).toEqual({
    downloaded: 40,
    total: 100,
    startedAt: started,
    updatedAt: started + 1000,
  });
  store.stopProgressListener();
  store.stopProgressListener();
  expect(stop).toHaveBeenCalledOnce();
});

test("library errors provide actionable translations without hiding unknown diagnostics", async () => {
  const { describeLibraryError, formatBytes } = await import("#lib/stores/library.svelte.ts");
  for (const message of [
    "cannot remove a voice pack while its session is active",
    "voice pack with the same content is already imported",
    "preset with the same content is already installed",
    "this plugin is already installed",
    "this plugin is already installed elsewhere",
    "manifest.json in archive",
    "manifest.json",
    "file is not a valid preset.json",
    "checksum mismatch",
    "not enough disk space",
    "pack requires app version",
    "repository request failed",
    "pack is not installed",
  ]) {
    expect(describeLibraryError(message)).not.toBe(message);
  }
  expect(describeLibraryError("unknown")).toBe("unknown");
  expect(formatBytes(null)).toBe("—");
  expect(formatBytes(10)).toBe("10 B");
  expect(formatBytes(1024)).toBe("1.0 KB");
  expect(formatBytes(1024 ** 3)).toBe("1.0 GB");
});
