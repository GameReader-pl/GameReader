import { expect, test, vi } from "vitest";
import { commands } from "#lib/bindings.ts";
import {
  installItem,
  uninstallItem,
  itemKey,
  formatBytes,
  formatSpeed,
  progressPercent,
  progressSpeed,
  progressFor,
  type InstallActions,
} from "#lib/stores/install-actions.svelte.ts";
import { catalogItem } from "./catalog-fixture";
const actions = (): InstallActions => ({
  items: [],
  busy: {},
  progress: {},
  error: null,
  setItems: vi.fn(),
  setBusy: vi.fn(),
  setProgress: vi.fn(),
  setError: vi.fn(),
  setInstalled: vi.fn(),
  removeItem: vi.fn(),
});
test("install actions update installed state only on success and always clear busy/progress", async () => {
  const a = actions(),
    item = catalogItem();
  const install = vi.spyOn(commands, "installVoicePackEntry").mockResolvedValue(null);
  await installItem(a, item);
  expect(a.setInstalled).toHaveBeenCalledWith(item, true);
  expect(a.setBusy).toHaveBeenLastCalledWith(itemKey(item), false);
  expect(a.setProgress).toHaveBeenCalledWith(itemKey(item), undefined);
  install.mockRejectedValueOnce("Download failed");
  await installItem(a, item);
  expect(a.setError).toHaveBeenLastCalledWith("Download failed");
  expect(a.setInstalled).toHaveBeenCalledTimes(1);
  await installItem(a, { ...item, repository_id: null });
  await installItem(a, { ...item, entry_id: null });
  expect(install).toHaveBeenCalledTimes(2);
});
test("uninstall actions remove local rows, retain repository rows and report failures", async () => {
  const a = actions(),
    item = catalogItem();
  const remove = vi.spyOn(commands, "removeVoicePack").mockResolvedValue(null);
  const uninstall = vi.spyOn(commands, "uninstallVoicePackEntry").mockResolvedValue(null);
  await uninstallItem(a, item);
  expect(a.setInstalled).toHaveBeenCalledWith(item, false);
  const local = {
    ...item,
    source: "Local" as const,
    repository_id: null,
    entry_id: null,
    voice_pack_id: "pack",
  };
  await uninstallItem(a, local);
  expect(remove).toHaveBeenCalledWith("pack");
  expect(a.removeItem).toHaveBeenCalledWith(local);
  uninstall.mockRejectedValueOnce("In use");
  await uninstallItem(a, item);
  expect(a.setError).toHaveBeenLastCalledWith("In use");
  await uninstallItem(a, { ...local, voice_pack_id: null });
  expect(a.setBusy).toHaveBeenLastCalledWith(`local:${local.name}`, false);
  expect(uninstall).toHaveBeenCalledTimes(2);
});
test("download presentation handles unknown sizes, timing, units and completed progress", () => {
  for (const value of [null, undefined, -1, 0]) expect(formatBytes(value)).toBe("—");
  expect(formatBytes(10)).toBe("10 B");
  expect(formatBytes(1024)).toBe("1.0 KB");
  expect(formatBytes(1024 ** 2)).toBe("1.0 MB");
  expect(formatBytes(1024 ** 3)).toBe("1.0 GB");
  expect(formatSpeed(0)).toBe("—");
  expect(formatSpeed(1024)).toBe("1.0 KB/s");
  const p = { downloaded: 50, total: 100, startedAt: 1000, updatedAt: 3000 };
  expect(progressPercent(p)).toBe(50);
  expect(progressPercent({ ...p, downloaded: 150 })).toBe(100);
  expect(progressPercent({ ...p, total: null })).toBe(0);
  expect(progressPercent({ ...p, downloaded: null })).toBe(0);
  expect(progressSpeed(p)).toBe(25);
  expect(progressSpeed({ ...p, updatedAt: 1000 })).toBe(0);
  expect(progressSpeed({ ...p, downloaded: null })).toBe(0);
  expect(progressFor({}, { ...catalogItem(), repository_id: null })).toBeUndefined();
});
