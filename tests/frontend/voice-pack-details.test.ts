import { beforeEach, expect, test, vi } from "vitest";
import { commands, events, type VoicePack_Serialize } from "#lib/bindings.ts";
import { voicePackDetailsStore as store, parseKey } from "#lib/stores/voice-pack-details.svelte.ts";
import { catalogItem } from "./catalog-fixture";
beforeEach(() => {
  store.item = null;
  store.error = null;
  store.busy = {};
  store.progress = {};
  store.stopProgressListener();
});
test("detail loading resolves local and repository identities and reports absent or failed queries", async () => {
  expect(parseKey("repo:entry:extra")).toEqual({ repo: "repo", id: "entry:extra" });
  expect(parseKey("pack")).toEqual({ repo: "local", id: "pack" });
  vi.spyOn(commands, "listVoicePacks").mockResolvedValue([
    {
      id: "pack",
      name: "Local",
      version: "1.0",
      zip_size_bytes: 1024,
      preset: null,
      plugin: null,
      cover_path: null,
      author: "A",
      tts_engine: "T",
    } as VoicePack_Serialize,
  ]);
  await store.load("pack");
  expect(store.item).toMatchObject({
    name: "Local",
    installed: true,
    has_preset: false,
    has_plugin: false,
  });
  // Details are only opened by installed-pack id (`local:<id>`); any other
  // key resolves from the item the caller navigated with.
  const item = catalogItem();
  await store.load("repo:entry");
  expect(store.error).toContain("Nie znaleziono");
  await store.load("repo:entry", item);
  expect(store.error).toBeNull();
  expect(store.item).toEqual(item);
  vi.mocked(commands.listVoicePacks).mockRejectedValue("Offline");
  await store.load("pack");
  expect(store.error).toBe("Offline");
  expect(store.loading).toBe(false);
});
test("detail install/uninstall update the selected item and clear failed download state", async () => {
  const item = catalogItem();
  store.item = item;
  const install = vi.spyOn(commands, "installVoicePackEntry").mockResolvedValue(null);
  vi.spyOn(commands, "uninstallVoicePackEntry").mockResolvedValue(null);
  const remove = vi.spyOn(commands, "removeVoicePack").mockResolvedValue(null);
  await store.install(item);
  expect(store.item?.installed).toBe(true);
  await store.uninstall(item);
  expect(store.item?.installed).toBe(false);
  store.progress["repo:entry"] = { downloaded: 1, total: 2, startedAt: 0, updatedAt: 1 };
  install.mockRejectedValue("Download failed");
  await store.install(item);
  expect(store.error).toBe("Download failed");
  expect(store.progressFor(item)).toBeUndefined();
  expect(store.busy[store.itemKey(item)]).toBe(false);
  await store.uninstall(catalogItem({ source: "Local", repository_id: null, entry_id: null }));
  expect(remove).toHaveBeenCalledWith("pack");
  install.mockClear();
  await store.install(catalogItem({ repository_id: null }));
  expect(install).not.toHaveBeenCalled();
});
test("detail progress listens once, ignores unrelated downloads and preserves start time", async () => {
  const stop = vi.fn();
  const listen = vi.spyOn(events.artifactDownloadProgress, "listen").mockResolvedValue(stop);
  await store.startProgressListener();
  await store.startProgressListener();
  expect(listen).toHaveBeenCalledOnce();
  const callback = listen.mock.calls[0][0];
  const event = {
    payload: { repository_id: "repo", entry_id: "entry", downloaded: 1, total: 10 },
  } as never;
  callback(event);
  expect(store.progress).toEqual({});
  store.busy["repo:entry"] = true;
  callback(event);
  const start = store.progress["repo:entry"].startedAt;
  callback(event);
  expect(store.progress["repo:entry"].startedAt).toBe(start);
  store.stopProgressListener();
  expect(stop).toHaveBeenCalledOnce();
});
