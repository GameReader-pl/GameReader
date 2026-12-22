import { commands, events } from "#lib/bindings.ts";
import type { ShortcutStatus } from "#lib/bindings.ts";

/**
 * Live registration state for every configured global shortcut.
 *
 * The backend owns the transport selection and publishes complete
 * `ShortcutStatus` snapshots through `get_shortcut_status` and
 * `shortcuts-status-changed`. This store never infers support from the OS or
 * from a failed read: a missing snapshot stays unknown, and a read error keeps
 * the last known snapshot only for diagnostics, never as a fresh claim.
 *
 * Snapshot reads and event observation are recovered independently. A failed
 * `listen()` is exposed through {@link observationError}, and both
 * {@link refresh} and {@link retryRegistration} retry the subscription before
 * loading a fresh snapshot, so the visible recovery buttons can restore a
 * dropped event stream without remounting the page.
 */
class ShortcutStatusStore {
  status = $state<ShortcutStatus | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** Recoverable failure to subscribe to live status events. */
  observationError = $state<string | null>(null);
  /** Whether status events are currently observed. */
  observing = $state(false);
  retrying = $state(false);
  retryError = $state<string | null>(null);

  loaded = $derived(this.status !== null);

  #started = false;
  #loadingPromise: Promise<void> | null = null;
  #subscribePromise: Promise<void> | null = null;
  #unlisten: (() => void) | null = null;
  #statusVersion = 0;
  #generation = 0;

  /**
   * Starts observation and refreshes the current snapshot.
   *
   * Repeated calls never install a second listener, but they do load a fresh
   * snapshot. If the first subscription failed, a later call retries it.
   */
  async hydrate(): Promise<void> {
    const generation = this.#generation;
    this.#started = true;
    await this.#ensureSubscription();
    if (generation !== this.#generation) return;
    await this.load();
  }

  /** Fetches one snapshot. Concurrent callers share the in-flight request. */
  async load(): Promise<void> {
    if (this.#loadingPromise) return this.#loadingPromise;

    const generation = this.#generation;
    const version = this.#statusVersion;
    this.loading = true;
    this.error = null;
    const pending = commands
      .getShortcutStatus()
      .then((status) => {
        if (generation !== this.#generation || version !== this.#statusVersion) return;
        this.status = status;
      })
      .catch((cause) => {
        if (generation === this.#generation) this.error = String(cause);
      })
      .finally(() => {
        if (generation === this.#generation) {
          this.loading = false;
          this.#loadingPromise = null;
        }
      });
    this.#loadingPromise = pending;
    return pending;
  }

  /**
   * Restores event observation when needed and loads a fresh snapshot.
   *
   * This is the user-facing recovery path. It is deliberately not a no-op
   * when the listener failed: a snapshot alone cannot observe a later portal
   * activation, so the subscription is retried first.
   */
  async refresh(): Promise<void> {
    if (!this.#started) return;
    const generation = this.#generation;
    if (this.#loadingPromise) await this.#loadingPromise;
    if (generation !== this.#generation) return;
    await this.#ensureSubscription();
    if (generation !== this.#generation) return;
    await this.load();
  }

  /** Retries backend registration and refreshes the observed state. */
  async retryRegistration(): Promise<void> {
    if (this.retrying) return;
    const generation = this.#generation;
    this.retrying = true;
    this.retryError = null;
    try {
      await commands.retryShortcutRegistration();
      if (generation === this.#generation) await this.refresh();
    } catch (cause) {
      if (generation === this.#generation) this.retryError = String(cause);
    } finally {
      if (generation === this.#generation) this.retrying = false;
    }
  }

  /** Stops listening and clears state so the next page mount starts fresh. */
  dispose(): void {
    ++this.#generation;
    this.#started = false;
    this.#loadingPromise = null;
    this.#subscribePromise = null;
    const unlisten = this.#unlisten;
    this.#unlisten = null;
    unlisten?.();
    this.status = null;
    this.loading = false;
    this.error = null;
    this.observationError = null;
    this.observing = false;
    this.retrying = false;
    this.retryError = null;
  }

  async #ensureSubscription(): Promise<void> {
    if (this.observing) return;
    if (this.#subscribePromise) return this.#subscribePromise;

    const generation = this.#generation;
    const pending = (async () => {
      try {
        const unlisten = await events.shortcutsStatusChanged.listen((event) => {
          if (generation !== this.#generation) return;
          ++this.#statusVersion;
          this.status = event.payload;
          this.error = null;
        });
        if (generation !== this.#generation) {
          unlisten();
          return;
        }
        this.#unlisten = unlisten;
        this.observing = true;
        this.observationError = null;
      } catch (cause) {
        if (generation === this.#generation) {
          this.observing = false;
          this.observationError = String(cause);
          console.warn("shortcut status: failed to listen for changes", cause);
        }
      } finally {
        if (generation === this.#generation) this.#subscribePromise = null;
      }
    })();
    this.#subscribePromise = pending;
    return pending;
  }
}

export const shortcutStatusStore = new ShortcutStatusStore();
