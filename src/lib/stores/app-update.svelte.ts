import { commands, events } from "#lib/bindings.ts";
import type { AppUpdateStatus } from "#lib/bindings.ts";
import { log } from "#lib/logger.ts";
import { settingsStore } from "#lib/stores/settings.svelte.ts";

/**
 * Mirror of the backend's app update status.
 *
 * The backend owns the flow and publishes complete snapshots, so the commands
 * return nothing: their progress and failures arrive as a new {@link status}.
 * A window recreated after a session hydrates the same state.
 */
class AppUpdateStore {
  status = $state<AppUpdateStatus | null>(null);
  /** Whether an operation requested in this window has not finished. */
  busy = $state(false);

  #hydrating: Promise<void> | null = null;
  #receivedEvent = false;

  /** Subscribes and loads the current status. Repeated calls share the work. */
  hydrate(): Promise<void> {
    this.#hydrating ??= this.#connect().catch((cause: unknown) => {
      this.#hydrating = null;
      log.warn("app-update", "Could not read the update status", { error: String(cause) });
    });
    return this.#hydrating;
  }

  check = () => this.#run(() => commands.checkForAppUpdate());

  download = () => this.#run(() => commands.downloadAppUpdate());

  /** Installs the downloaded update, which closes the app. */
  install = () =>
    this.#run(async () => {
      // The installer ends the process; debounced settings would be lost.
      await settingsStore.flushAll();
      await commands.installAppUpdate();
    });

  async #connect(): Promise<void> {
    await events.appUpdateStatusChanged.listen((event) => {
      this.#receivedEvent = true;
      this.status = event.payload;
    });
    const snapshot = await commands.getAppUpdateStatus();
    // An event is newer than a snapshot requested before it.
    if (!this.#receivedEvent) this.status = snapshot;
  }

  async #run(operation: () => Promise<void>): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      await operation();
    } catch (cause) {
      log.error("app-update", "An update command failed", { error: String(cause) });
    } finally {
      this.busy = false;
    }
  }
}

export const appUpdateStore = new AppUpdateStore();
