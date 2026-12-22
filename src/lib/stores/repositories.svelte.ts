import { commands, events, type Repository } from "#lib/bindings.ts";
import { success, info, destructive as destructiveToast } from "#lib/stores/toast.svelte.ts";

/**
 * Manages the list of repository sources (add / remove / enable / refresh). Catalog
 * browsing lives in the Library page / library store, not here.
 */
class RepositoriesStore {
  items = $state<Repository[]>([]);
  loading = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);
  refreshCooldownSeconds = $state(0);

  #unlisten: (() => void) | null = null;
  #refreshing = $state(false);

  get canRefresh(): boolean {
    return !this.busy && !this.#refreshing && this.refreshCooldownSeconds === 0;
  }

  #startRefreshCooldown(): void {
    const deadline = performance.now() + 10_000;
    const tick = () => {
      this.refreshCooldownSeconds = Math.max(0, Math.ceil((deadline - performance.now()) / 1000));
      if (this.refreshCooldownSeconds > 0) setTimeout(tick, 1000);
    };
    tick();
  }

  async load(): Promise<void> {
    this.loading = true;
    this.error = null;
    try {
      this.items = await commands.listRepositories();
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loading = false;
    }
  }

  async add(name: string, url: string): Promise<boolean> {
    this.busy = true;
    this.error = null;
    try {
      await commands.addRepository(name, url);
      await this.load();
      success("Dodano repozytorium");
      return true;
    } catch (e) {
      const message = describeRepoError(e);
      this.error = message;
      destructiveToast("Nie udało się dodać repozytorium", message);
      return false;
    } finally {
      this.busy = false;
    }
  }

  async remove(id: string): Promise<void> {
    this.error = null;
    try {
      await commands.removeRepository(id);
      await this.load();
      info("Usunięto repozytorium");
    } catch (e) {
      const message = describeRepoError(e);
      this.error = message;
      destructiveToast("Nie udało się usunąć repozytorium", message);
    }
  }

  async setEnabled(id: string, enabled: boolean): Promise<void> {
    this.error = null;
    try {
      await commands.setRepositoryEnabled(id, enabled);
      await this.load();
      info(enabled ? "Włączono repozytorium" : "Wyłączono repozytorium");
    } catch (e) {
      const message = describeRepoError(e);
      this.error = message;
      destructiveToast("Nie udało się zmienić stanu repozytorium", message);
    }
  }

  async refresh(id: string): Promise<void> {
    await this.#refresh(() => commands.refreshRepository(id), "Odświeżono repozytorium");
  }

  async refreshAll(): Promise<void> {
    await this.#refresh(
      () => commands.refreshAllRepositories(),
      "Odświeżono wszystkie repozytoria",
    );
  }

  async #refresh(request: () => Promise<unknown>, message: string): Promise<void> {
    if (!this.canRefresh) return;
    this.#refreshing = true;
    this.busy = true;
    this.#startRefreshCooldown();
    this.error = null;
    try {
      await request();
      await this.load();
      success(message);
    } catch (e) {
      const message = describeRepoError(e);
      this.error = message;
      destructiveToast("Nie udało się odświeżyć", message);
    } finally {
      this.#refreshing = false;
      this.busy = false;
    }
  }

  /** Reloads the list whenever a background refresh completes. */
  async startListener(): Promise<void> {
    if (this.#unlisten) return;
    this.#unlisten = await events.repositoryRefreshed.listen(() => {
      void this.load();
    });
  }

  stopListener(): void {
    this.#unlisten?.();
    this.#unlisten = null;
  }
}

type ProtectedRepositoryError = {
  code: "built_in";
  message: string;
};

function isProtectedRepositoryError(error: unknown): error is ProtectedRepositoryError {
  return (
    typeof error === "object" &&
    error !== null &&
    (error as { code?: unknown }).code === "built_in" &&
    typeof (error as { message?: unknown }).message === "string"
  );
}

export function describeRepoError(error: unknown): string {
  if (isProtectedRepositoryError(error)) {
    return "To repozytorium jest wbudowane — nie można go wyłączyć ani usunąć.";
  }
  const message = typeof error === "string" ? error : String(error);
  if (message.startsWith("repository with URL")) {
    return "To repozytorium zostało już dodane.";
  }
  if (message.startsWith("invalid repository URL")) {
    return "Nieprawidłowy adres URL. Wymagany jest adres https://.";
  }
  if (message.startsWith("repository name must")) {
    return "Nazwa repozytorium nie może być pusta.";
  }
  if (message.startsWith("repository request failed")) {
    return "Nie udało się pobrać katalogu z repozytorium.";
  }
  return message;
}

export const repositoriesStore = new RepositoriesStore();
