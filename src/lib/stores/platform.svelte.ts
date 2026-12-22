import { commands, type PlatformCapabilities } from "#lib/bindings.ts";

/**
 * Capabilities of the running platform adapter, loaded once from the backend.
 *
 * Every flag is `false` until a successful load, so a pending or failed read can
 * never enable a runtime action the platform does not implement. The UI should
 * pair this store with a retry notice instead of guessing from the OS.
 */
class PlatformStore {
  state = $state<PlatformCapabilities | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);

  loaded = $derived(this.state !== null);
  hooks = $derived(this.state?.hooks_supported === true);
  portal = $derived(this.state?.portal_capture_supported === true);
  directCapture = $derived(this.state !== null && !this.portal);
  captureDevices = $derived(this.state?.capture_devices_supported === true);
  ducking = $derived(this.state?.audio_ducking_supported === true);
  overlay = $derived(this.state?.external_overlay_supported === true);
  /** Backend explanation when {@link overlay} is false; never inferred locally. */
  overlayReason = $derived(this.state?.external_overlay_reason ?? null);

  #inflight: Promise<void> | null = null;
  #request = 0;

  /** Loads the capability report once; concurrent callers share the request. */
  async load(): Promise<void> {
    if (this.state) return;
    if (this.#inflight) return this.#inflight;

    const request = ++this.#request;
    this.loading = true;
    this.error = null;
    const pending = commands
      .getPlatformCapabilities()
      .then((capabilities) => {
        if (request === this.#request) this.state = capabilities;
      })
      .catch((cause) => {
        if (request === this.#request) this.error = String(cause);
      })
      .finally(() => {
        if (request === this.#request) {
          this.loading = false;
          this.#inflight = null;
        }
      });
    this.#inflight = pending;
    return pending;
  }

  /** Discards the cached report and asks the backend again. */
  async reload(): Promise<void> {
    this.state = null;
    this.error = null;
    await this.load();
  }
}

export const platformStore = new PlatformStore();
