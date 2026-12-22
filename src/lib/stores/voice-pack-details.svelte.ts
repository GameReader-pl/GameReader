import { commands, events, type CatalogItemView } from "#lib/bindings.ts";
import { type DownloadProgress, itemKey, progressFor } from "#lib/stores/install-actions.svelte.ts";
import { describeLibraryError } from "#lib/stores/library.svelte.ts";

export type { DownloadProgress };

interface ParsedKey {
  repo: string;
  id: string;
}

export function parseKey(key: string): ParsedKey {
  const idx = key.indexOf(":");
  if (idx < 0) return { repo: "local", id: key };
  return { repo: key.slice(0, idx), id: key.slice(idx + 1) };
}

class VoicePackDetailsStore {
  item = $state<CatalogItemView | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  busy = $state<Record<string, boolean>>({});
  progress = $state<Record<string, DownloadProgress>>({});

  #unlisten: (() => void) | null = null;

  itemKey = itemKey;

  progressFor(item: CatalogItemView): DownloadProgress | undefined {
    return progressFor(this.progress, item);
  }

  async load(key: string, navItem?: CatalogItemView): Promise<void> {
    this.loading = true;
    this.error = null;
    if (navItem) {
      this.item = navItem;
    }
    try {
      const parsed = parseKey(key);
      let found: CatalogItemView | null = null;
      if (parsed.repo === "local") {
        const packs = await commands.listVoicePacks();
        const pack = packs.find((p) => p.id === parsed.id);
        if (pack) {
          found = {
            content_type: "VoicePacks",
            source: "Local",
            repository_id: null,
            repository_name: null,
            entry_id: null,
            voice_pack_id: pack.id,
            name: pack.name,
            version: pack.version,
            published_at: null,
            file_size_bytes: pack.zip_size_bytes,
            installed: true,
            // Local imports have no upstream feed to lag behind.
            installed_version: pack.version,
            update_available: false,
            is_new: false,
            description: pack.description ?? null,
            tts_engine: pack.tts_engine,
            tts_voice: pack.tts_voice ?? null,
            author: pack.author,
            locale: pack.locale ?? null,
            has_preset: pack.preset !== null,
            has_plugin: pack.plugin !== null,
            cover_url: pack.cover_path,
            requirements: pack.requirements ?? [],
          };
        }
      }
      if (found) {
        this.item = found;
      } else if (!navItem) {
        this.error = "Nie znaleziono voicepacka.";
      }
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loading = false;
    }
  }

  async startProgressListener(): Promise<void> {
    if (this.#unlisten) return;
    this.#unlisten = await events.artifactDownloadProgress.listen((e) => {
      const key = `${e.payload.repository_id}:${e.payload.entry_id}`;
      if (!this.busy[key]) return;
      const now = Date.now();
      const existing = this.progress[key];
      this.progress[key] = {
        downloaded: e.payload.downloaded,
        total: e.payload.total,
        startedAt: existing?.startedAt ?? now,
        updatedAt: now,
      };
    });
  }

  stopProgressListener(): void {
    this.#unlisten?.();
    this.#unlisten = null;
  }

  #setInstalled(target: CatalogItemView, installed: boolean): void {
    const key = this.itemKey(target);
    if (this.item && this.itemKey(this.item) === key) {
      this.item = { ...this.item, installed };
    }
  }

  #clearProgress(item: CatalogItemView): void {
    if (!item.repository_id || !item.entry_id) return;
    const key = `${item.repository_id}:${item.entry_id}`;
    delete this.progress[key];
  }

  async install(item: CatalogItemView): Promise<void> {
    if (!item.repository_id || !item.entry_id) return;
    const key = this.itemKey(item);
    this.busy[key] = true;
    this.error = null;
    try {
      await commands.installVoicePackEntry(item.repository_id, item.entry_id);
      this.#setInstalled(item, true);
    } catch (e) {
      this.error = describeLibraryError(String(e));
    } finally {
      this.busy[key] = false;
      this.#clearProgress(item);
    }
  }

  async uninstall(item: CatalogItemView): Promise<void> {
    const key = this.itemKey(item);
    this.busy[key] = true;
    this.error = null;
    try {
      if (item.source === "Local" && item.voice_pack_id) {
        await commands.removeVoicePack(item.voice_pack_id);
        return;
      }
      if (!item.repository_id || !item.entry_id) return;
      await commands.uninstallVoicePackEntry(item.repository_id, item.entry_id);
      this.#setInstalled(item, false);
    } catch (e) {
      this.error = describeLibraryError(String(e));
    } finally {
      this.busy[key] = false;
    }
  }
}

export const voicePackDetailsStore = new VoicePackDetailsStore();
