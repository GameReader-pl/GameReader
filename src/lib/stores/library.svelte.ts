import {
  commands,
  events,
  type CatalogItemView,
  type CatalogQuery,
  type RepositoryId,
} from "#lib/bindings.ts";
import { type DownloadProgress, itemKey, progressFor } from "#lib/stores/install-actions.svelte.ts";
import { success, info, destructive as destructiveToast } from "#lib/stores/toast.svelte.ts";
import { SvelteSet } from "svelte/reactivity";
import { ROUTES } from "#lib/routes.ts";

export type { DownloadProgress };

const PAGE_SIZE = 60;
const SORT_QUERY = {
  newest: { sort: "PublishedAt", sort_dir: "Desc" },
  alphabetical: { sort: "Title", sort_dir: "Asc" },
} as const satisfies Record<string, Pick<CatalogQuery, "sort" | "sort_dir">>;

/**
 * Which Library tab a store feeds. `library` ("Moja Biblioteka") lists every
 * installed pack straight from the installed-pack table (`list_library`), so
 * it works offline and survives a repository being disabled, removed or
 * dropping the pack. `discover` ("Odkrywaj") pages through the enabled
 * repositories' catalogs (`query_discover`). Each tab owns its filters and
 * items, so switching tabs shows that tab's last results while they refresh.
 */
export type LibraryScope = "library" | "discover";

type Page = { items: CatalogItemView[]; total: number };
type Filters = Pick<CatalogQuery, "repository_ids" | "search" | "sort" | "sort_dir">;

export class LibraryFeedStore {
  readonly scope: LibraryScope;

  repositoryIds = new SvelteSet<RepositoryId>();
  search = $state("");
  sort = $state<"newest" | "alphabetical">("newest");

  items = $state<CatalogItemView[]>([]);
  total = $state(0);
  loading = $state(false);
  error = $state<string | null>(null);
  nextPageError = $state<string | null>(null);

  progress = $state<Record<string, DownloadProgress>>({});
  busy = $state<Record<string, boolean>>({});

  #offset = 0;
  #revision = 0;
  #loadedFilters = $state<string | null>(null);
  #unlisten: (() => void) | null = null;

  hasMore = $derived(this.items.length < this.total);
  canLoadNextPage = $derived(
    this.hasMore && !this.loading && this.#loadedFilters === JSON.stringify(this.#filters()),
  );

  itemKey = itemKey;

  constructor(scope: LibraryScope) {
    this.scope = scope;
  }

  #filters(): Filters {
    return {
      repository_ids: Array.from(this.repositoryIds),
      search: this.search.trim() || null,
      ...SORT_QUERY[this.sort],
    };
  }

  async #fetch(offset: number, filters: Filters): Promise<Page> {
    if (this.scope === "library") {
      // Installed packs number in the dozens: the feed is not paginated.
      const items = await commands.listLibrary(filters);
      return { items, total: items.length };
    }
    return commands.queryDiscover({
      content_type: "VoicePacks",
      ...filters,
      limit: PAGE_SIZE,
      offset,
    });
  }

  async resetAndQuery(): Promise<void> {
    const revision = ++this.#revision;
    const filters = this.#filters();
    this.#loadedFilters = null;
    this.loading = true;
    this.error = null;
    this.nextPageError = null;
    try {
      const page = await this.#fetch(0, filters);
      if (revision !== this.#revision) return;
      this.items = page.items;
      this.total = page.total;
      this.#offset = page.items.length;
      this.#loadedFilters = JSON.stringify(filters);
    } catch (e) {
      if (revision !== this.#revision) return;
      this.error = String(e);
    } finally {
      if (revision === this.#revision) this.loading = false;
    }
  }

  async loadNextPage(): Promise<void> {
    if (!this.canLoadNextPage) return;
    const revision = this.#revision;
    const filters = this.#filters();
    this.loading = true;
    this.nextPageError = null;
    try {
      const page = await this.#fetch(this.#offset, filters);
      if (revision !== this.#revision) return;
      this.items = [...this.items, ...page.items];
      this.total = page.items.length === 0 ? this.items.length : page.total;
      this.#offset += page.items.length;
    } catch (e) {
      if (revision !== this.#revision) return;
      this.nextPageError = describeLibraryError(String(e));
    } finally {
      if (revision === this.#revision) this.loading = false;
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

  progressFor(item: CatalogItemView): DownloadProgress | undefined {
    return progressFor(this.progress, item);
  }

  toggleRepository(id: RepositoryId): void {
    if (this.repositoryIds.has(id)) this.repositoryIds.delete(id);
    else this.repositoryIds.add(id);
  }

  resetFilters(): void {
    this.repositoryIds.clear();
    this.search = "";
  }

  #patch(target: CatalogItemView, patch: Partial<CatalogItemView>): void {
    const key = this.itemKey(target);
    this.items = this.items.map((item) =>
      this.itemKey(item) === key ? { ...item, ...patch } : item,
    );
  }

  #dropFromList(key: string): void {
    const before = this.items.length;
    this.items = this.items.filter((i) => this.itemKey(i) !== key);
    this.total = Math.max(0, this.total - (before - this.items.length));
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
      this.#patch(item, {
        installed: true,
        installed_version: item.version,
        update_available: false,
      });
      success("Zainstalowano voicepack", item.name);
    } catch (e) {
      this.error = describeLibraryError(String(e));
      destructiveToast("Nie udało się zainstalować", describeLibraryError(String(e)));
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
      if (item.repository_id && item.entry_id) {
        await commands.uninstallVoicePackEntry(item.repository_id, item.entry_id);
        info("Odinstalowano", item.name);
      } else if (item.voice_pack_id) {
        // A local import is deleted outright.
        await commands.removeVoicePack(item.voice_pack_id);
        info("Usunięto voicepack", item.name);
      } else {
        return;
      }
      if (this.scope === "library") {
        this.#dropFromList(key);
      } else {
        this.#patch(item, {
          installed: false,
          installed_version: null,
          update_available: false,
          voice_pack_id: null,
        });
      }
    } catch (e) {
      this.error = describeLibraryError(String(e));
      destructiveToast("Nie udało się odinstalować", describeLibraryError(String(e)));
    } finally {
      this.busy[key] = false;
    }
  }

  async update(item: CatalogItemView): Promise<void> {
    if (!item.repository_id || !item.entry_id) return;
    const key = this.itemKey(item);
    this.busy[key] = true;
    this.error = null;
    try {
      const updated = await commands.updateVoicePackEntry(item.repository_id, item.entry_id);
      if (updated) {
        this.#patch(item, { installed_version: item.version, update_available: false });
        success("Zaktualizowano voicepack", item.name);
      }
      // `false` means another session (or a prior click) already applied
      // this update — nothing to patch, and not an error worth surfacing.
    } catch (e) {
      this.error = describeLibraryError(String(e));
      destructiveToast("Nie udało się zaktualizować", describeLibraryError(String(e)));
    } finally {
      this.busy[key] = false;
      this.#clearProgress(item);
    }
  }

  async refresh(): Promise<void> {
    await this.resetAndQuery();
  }
}

export function describeLibraryError(message: string): string {
  if (message.includes("cannot remove a voice pack while its session is active")) {
    return "Nie można usunąć voicepacka, gdy trwa z nim sesja. Zatrzymaj sesję i spróbuj ponownie.";
  }
  if (message.startsWith("voice pack with the same content is already imported")) {
    return "Ten voicepack jest już zainstalowany.";
  }
  if (message.startsWith("preset with the same content is already installed")) {
    return "Ten preset jest już zainstalowany.";
  }
  if (
    message === "this plugin is already installed" ||
    message.startsWith("this plugin is already installed")
  ) {
    return "Ta wtyczka jest już zainstalowana.";
  }
  if (message.includes("manifest.json in") || message.includes("manifest.json")) {
    return "Archiwum wtyczki nie zawiera prawidłowego manifestu.";
  }
  if (message.includes("is not a valid preset.json")) {
    return "Plik presetu ma nieprawidłowy format.";
  }
  if (message.includes("checksum mismatch")) {
    return "Suma kontrolna pobranego pliku nie zgadza się — pobieranie odrzucone.";
  }
  if (message.startsWith("not enough disk space")) {
    return "Za mało miejsca na dysku, aby pobrać ten element.";
  }
  if (message.includes("requires app version")) {
    return "Ten element wymaga nowszej wersji aplikacji.";
  }
  if (message.startsWith("repository request failed")) {
    return "Pobieranie nie powiodło się — sprawdź połączenie.";
  }
  if (message.includes("is not installed")) {
    return "Ten voicepack nie jest już zainstalowany — odśwież bibliotekę.";
  }
  return message;
}

export function formatBytes(bytes: number | null): string {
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

/** "Moja Biblioteka": every installed pack. */
export const myLibraryStore = new LibraryFeedStore("library");
/** "Odkrywaj": the enabled repositories' catalogs. */
export const discoverStore = new LibraryFeedStore("discover");

/** The store that feeds the Library tab at `pathname`. */
export function libraryStoreFor(pathname: string): LibraryFeedStore {
  return pathname.startsWith(ROUTES.libraryInstalled) ? myLibraryStore : discoverStore;
}
