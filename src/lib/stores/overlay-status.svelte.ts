import { commands, events } from "#lib/bindings.ts";
import type { OverlayOperationalStatus } from "#lib/bindings.ts";

/**
 * Live operational state of the external overlay.
 *
 * The backend owns this status and publishes complete
 * `OverlayOperationalStatus` snapshots through `get_overlay_status` and
 * `overlay-status-changed`. This store is intentionally separate from
 * `platformStore`: an overlay capability can stay supported while a particular
 * portal source, monitor layout, renderer or window fails. A failed action is
 * never inferred from the platform flag, and a snapshot read failure never
 * pretends the overlay is healthy.
 *
 * The main window is destroyed during a session. A recreated session page
 * calls {@link hydrate} so a failure retained by the backend is visible
 * without relying on a toast emitted while no webview existed.
 */
class OverlayStatusStore {
  status = $state<OverlayOperationalStatus | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** Recoverable failure to subscribe to live overlay status events. */
  observationError = $state<string | null>(null);
  /** Whether overlay status events are currently observed. */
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
   * Starts observation and loads the retained snapshot.
   *
   * Repeated calls never install a second listener, but they do read a fresh
   * snapshot. If the first subscription failed, a later call retries it.
   */
  async hydrate(): Promise<void> {
    const generation = this.#generation;
    this.#started = true;
    await this.#ensureSubscription();
    if (generation !== this.#generation) return;
    await this.load();
  }

  /** Fetches one operational snapshot. Concurrent callers share the request. */
  async load(): Promise<void> {
    if (this.#loadingPromise) return this.#loadingPromise;

    const generation = this.#generation;
    const version = this.#statusVersion;
    this.loading = true;
    this.error = null;
    const pending = commands
      .getOverlayStatus()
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
   * A snapshot alone cannot observe the next failure, so a failed listener is
   * retried instead of leaving the page permanently blind.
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

  /**
   * Retries the ordinary overlay toggle after a presenter/window failure and
   * refreshes the retained status even when no live event was observed.
   */
  async retry(): Promise<void> {
    if (this.retrying) return;
    const generation = this.#generation;
    this.retrying = true;
    this.retryError = null;
    try {
      await commands.toggleOverlay();
      if (generation === this.#generation) await this.refresh();
    } catch (cause) {
      if (generation === this.#generation) this.retryError = String(cause);
    } finally {
      if (generation === this.#generation) this.retrying = false;
    }
  }

  /** Stops listening and clears state so a new window starts from a snapshot. */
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
        const unlisten = await events.overlayStatusChanged.listen((event) => {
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
          console.warn("overlay status: failed to listen for changes", cause);
        }
      } finally {
        if (generation === this.#generation) this.#subscribePromise = null;
      }
    })();
    this.#subscribePromise = pending;
    return pending;
  }
}

export const overlayStatusStore = new OverlayStatusStore();
