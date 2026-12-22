import { commands, events, type CatalogItemView } from "#lib/bindings.ts";
import { describeLibraryError } from "#lib/stores/library.svelte.ts";

export type DownloadProgress = {
  downloaded: number | null;
  total: number | null;
  /** Timestamp of the first progress event (ms since epoch). */
  startedAt: number;
  /** Timestamp of the latest progress event (ms since epoch). */
  updatedAt: number;
};

function progressKey(
  repositoryId: string | null | undefined,
  entryId: string | null | undefined,
): string | null {
  return repositoryId && entryId ? `${repositoryId}:${entryId}` : null;
}

export interface InstallActions {
  items: CatalogItemView[];
  busy: Record<string, boolean>;
  progress: Record<string, DownloadProgress>;
  error: string | null;
  setItems: (items: CatalogItemView[]) => void;
  setBusy: (key: string, value: boolean) => void;
  setProgress: (key: string, value: DownloadProgress | undefined) => void;
  setError: (error: string | null) => void;
  setInstalled: (target: CatalogItemView, installed: boolean) => void;
  removeItem: (target: CatalogItemView) => void;
}

export function itemKey(item: CatalogItemView): string {
  const repo = item.repository_id ?? "local";
  const id = item.entry_id ?? item.voice_pack_id ?? item.name;
  return `${repo}:${id}`;
}

export function installCommand(item: CatalogItemView): Promise<null> {
  return commands.installVoicePackEntry(item.repository_id!, item.entry_id!);
}

export function uninstallCommand(item: CatalogItemView): Promise<null> {
  if (item.source === "Local" && item.voice_pack_id) {
    return commands.removeVoicePack(item.voice_pack_id);
  }
  return commands.uninstallVoicePackEntry(item.repository_id!, item.entry_id!);
}

export function isLocalRemovable(item: CatalogItemView): boolean {
  return item.source === "Local" && !!item.voice_pack_id;
}

export async function installItem(actions: InstallActions, item: CatalogItemView): Promise<void> {
  if (!item.repository_id || !item.entry_id) return;
  const key = itemKey(item);
  actions.setBusy(key, true);
  actions.setError(null);
  try {
    await installCommand(item);
    actions.setInstalled(item, true);
  } catch (e) {
    actions.setError(describeLibraryError(String(e)));
  } finally {
    actions.setBusy(key, false);
    const pk = progressKey(item.repository_id, item.entry_id);
    if (pk) actions.setProgress(pk, undefined);
  }
}

export async function uninstallItem(actions: InstallActions, item: CatalogItemView): Promise<void> {
  const key = itemKey(item);
  actions.setBusy(key, true);
  actions.setError(null);
  try {
    if (isLocalRemovable(item)) {
      await uninstallCommand(item);
      actions.removeItem(item);
      return;
    }
    if (!item.repository_id || !item.entry_id) return;
    await uninstallCommand(item);
    actions.setInstalled(item, false);
  } catch (e) {
    actions.setError(describeLibraryError(String(e)));
  } finally {
    actions.setBusy(key, false);
  }
}

export function startProgressListener(
  progress: Record<string, DownloadProgress>,
): () => Promise<() => void> {
  return async () => {
    const unlisten = await events.artifactDownloadProgress.listen((e) => {
      const key = `${e.payload.repository_id}:${e.payload.entry_id}`;
      const now = Date.now();
      const existing = progress[key];
      progress[key] = {
        downloaded: e.payload.downloaded,
        total: e.payload.total,
        startedAt: existing?.startedAt ?? now,
        updatedAt: now,
      };
    });
    return unlisten;
  };
}

export function progressFor(
  progress: Record<string, DownloadProgress>,
  item: CatalogItemView,
): DownloadProgress | undefined {
  const key = progressKey(item.repository_id, item.entry_id);
  return key ? progress[key] : undefined;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${value.toFixed(1)} ${units[i]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  if (bytesPerSec <= 0) return "—";
  return `${formatBytes(bytesPerSec)}/s`;
}

export function progressPercent(p: DownloadProgress): number {
  if (!p.total || p.total <= 0 || p.downloaded == null) return 0;
  return Math.min(100, Math.round((p.downloaded / p.total) * 100));
}

export function progressSpeed(p: DownloadProgress): number {
  if (p.downloaded == null) return 0;
  const elapsed = (p.updatedAt - p.startedAt) / 1000;
  if (elapsed <= 0) return 0;
  return p.downloaded / elapsed;
}
