import { commands, events } from "#lib/bindings.ts";
import { debounce } from "#lib/utils/debounce.ts";
import type {
  AllSettings_Serialize,
  DeveloperSettings,
  OverlaySettings,
  ShortcutBinding,
  SoundSettings,
  SystemSettings,
} from "#lib/bindings.ts";

const DEBOUNCE_MS = 500;

class SettingsStore {
  state = $state<AllSettings_Serialize | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /**
   * The last failed global-system write. The optimistic value has already been
   * rolled back to the persisted snapshot when this is set, so every control
   * that edits system settings can say the save failed without showing a value
   * the database does not contain.
   */
  systemError = $state<string | null>(null);
  /** Fields in the failed system patch. A shared control only shows the error
   * when its own field was part of that write. */
  systemErrorFields = $state<ReadonlySet<string>>(new Set());

  loaded = $derived(this.state !== null);

  #pendingSound = $state<Partial<SoundSettings> | null>(null);
  #pendingSystem = $state<Partial<SystemSettings> | null>(null);
  #soundDebounce = debounce<[Partial<SoundSettings>]>(() => void this.#flushSound(), DEBOUNCE_MS);
  #systemDebounce = debounce<[Partial<SystemSettings>]>(() => this.#flushSystem(), DEBOUNCE_MS);

  #soundWritesInFlight = $state(0);
  #soundRevision = 0;
  #systemRevision = 0;
  /** Last value known to be persisted, used as the base for the next write and
   * as the rollback snapshot when a write fails. */
  #systemPersisted: SystemSettings | null = null;
  /** The `state` object the persisted snapshot belongs to. A replaced state
   * (a reload or a test seeding a fresh fixture) invalidates the snapshot. */
  #systemState: AllSettings_Serialize | null = null;
  #systemWriteInFlight: Promise<boolean> | null = null;
  #writes: Promise<unknown> = Promise.resolve();

  #hydrated = false;
  #unlisteners: Array<() => void> = [];

  async load(): Promise<void> {
    if (this.loading) return;
    this.loading = true;
    this.error = null;
    try {
      await this.hydrate();
      this.state = await commands.getAllSettings();
      this.#systemState = this.state;
      this.#systemPersisted = { ...this.state.system };
      this.systemError = null;
      this.systemErrorFields = new Set();
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loading = false;
    }
  }

  private async hydrate(): Promise<void> {
    if (this.#hydrated) return;
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    this.#hydrated = true;
    try {
      this.#unlisteners.push(
        await events.volumeChanged.listen((e) => {
          if (!this.state) return;
          if (this.#soundWritesInFlight > 0 || this.#pendingSound != null) return;
          const current = this.state.sound;
          if (current.volume === e.payload.volume) return;
          current.volume = e.payload.volume;
        }),
      );
    } catch {
      this.#hydrated = false;
    }
  }

  dispose(): void {
    for (const unlisten of this.#unlisteners) unlisten();
    this.#unlisteners = [];
    this.#hydrated = false;
  }

  async updateSystem(patch: Partial<SystemSettings>): Promise<void> {
    this.previewSystem(patch);
    if (!this.state) return;
    this.systemError = null;
    this.systemErrorFields = new Set();
    this.#pendingSystem = { ...(this.#pendingSystem ?? {}), ...patch };
    this.#systemDebounce.call(this.#pendingSystem);
  }

  previewSystem(patch: Partial<SystemSettings>): void {
    const current = this.state?.system;
    if (!current) return;
    if (this.#systemState !== this.state || this.#systemPersisted === null) {
      this.#systemState = this.state;
      this.#systemPersisted = { ...current };
    }
    ++this.#systemRevision;
    Object.assign(current, patch);
  }

  /**
   * Starts the debounced system write without making callers wait for it.
   *
   * The payload is built inside the serialized write so a later patch includes
   * an earlier write that has already landed. A failed write restores the last
   * persisted snapshot, never the optimistic value.
   */
  #flushSystem(): void {
    const pending = this.#pendingSystem;
    if (!pending || !this.state) return;
    this.#pendingSystem = null;
    const current = this.state.system;
    const revision = this.#systemRevision;
    Object.assign(current, pending);
    let attemptedBase: SystemSettings | null = null;
    const attempt = (async () => {
      try {
        const saved = await this.#write(async () => {
          const base = { ...(this.#systemPersisted ?? current) };
          attemptedBase = base;
          const saved = await commands.updateSystemSettings({ ...base, ...pending });
          this.#systemPersisted = saved;
          return saved;
        });
        this.systemError = null;
        this.systemErrorFields = new Set();
        if (revision === this.#systemRevision) Object.assign(current, saved);
        return true;
      } catch (e) {
        this.systemError = String(e);
        this.systemErrorFields = new Set(Object.keys(pending));
        this.error = String(e);
        if (revision === this.#systemRevision) {
          const persisted = attemptedBase ?? this.#systemPersisted;
          if (persisted) Object.assign(current, persisted);
        }
        return false;
      }
    })();
    this.#systemWriteInFlight = attempt;
    void attempt.finally(() => {
      if (this.#systemWriteInFlight === attempt) this.#systemWriteInFlight = null;
    });
  }

  /**
   * Flushes a debounced system update and waits until every system write has
   * settled. Returns `false` when any write failed; in that case each edited
   * value has been restored to the persisted snapshot. `/session` calls this
   * before `start_session`, because the native command reads the setting from
   * the database and must not race a write queued on the Settings page.
   */
  async flushSystem(): Promise<boolean> {
    let success = true;
    for (;;) {
      if (!this.state) return success;
      if (this.#pendingSystem) this.#systemDebounce.flush();
      const inFlight = this.#systemWriteInFlight;
      if (!inFlight) return success;
      success = (await inFlight) && success;
      if (this.#systemWriteInFlight === inFlight) this.#systemWriteInFlight = null;
    }
  }

  async updateSound(patch: Partial<SoundSettings>): Promise<void> {
    const current = this.state?.sound;
    if (!current) return;
    this.#soundDebounce.cancel();
    void this.#flushSound();
    const revision = ++this.#soundRevision;
    const previous = { ...current };
    Object.assign(current, patch);
    ++this.#soundWritesInFlight;
    try {
      const saved = await this.#write(() =>
        commands.updateSoundSettings({ ...previous, ...patch }),
      );
      if (revision === this.#soundRevision) Object.assign(current, saved);
    } catch (e) {
      if (revision === this.#soundRevision) {
        Object.assign(current, previous);
        this.error = String(e);
      }
    } finally {
      --this.#soundWritesInFlight;
    }
  }

  async updateOverlay(patch: Partial<OverlaySettings>): Promise<void> {
    const current = this.state?.overlay;
    if (!current) return;
    const previous = { ...current };
    Object.assign(current, patch);
    try {
      Object.assign(current, await commands.updateOverlaySettings({ ...previous, ...patch }));
    } catch (e) {
      Object.assign(current, previous);
      this.error = String(e);
    }
  }

  queueSound(patch: Partial<SoundSettings>): void {
    this.previewSound(patch);
    if (!this.state) return;
    this.#pendingSound = { ...(this.#pendingSound ?? {}), ...patch };
    this.#soundDebounce.call(this.#pendingSound);
  }

  previewSound(patch: Partial<SoundSettings>): void {
    const current = this.state?.sound;
    if (!current) return;
    ++this.#soundRevision;
    Object.assign(current, patch);
  }

  /** Writes debounced sound and system changes now. Resolves once every queued
   * write has settled, for callers that are about to end the process. */
  async flushAll(): Promise<void> {
    this.#soundDebounce.flush();
    this.#systemDebounce.flush();
    await this.#writes;
  }

  cancelAll(): void {
    this.#soundDebounce.cancel();
    this.#systemDebounce.cancel();
    const hadSound = this.#pendingSound !== null;
    const hadSystem = this.#pendingSystem !== null;
    this.#pendingSound = null;
    this.#pendingSystem = null;
    if (hadSound || hadSystem) void this.load();
  }

  async #flushSound(): Promise<void> {
    const pending = this.#pendingSound;
    if (!pending || !this.state) return;
    this.#pendingSound = null;
    ++this.#soundWritesInFlight;
    const revision = this.#soundRevision;
    const current = this.state.sound;
    const previous = { ...current };
    try {
      const saved = await this.#write(() =>
        commands.updateSoundSettings({ ...previous, ...pending }),
      );
      if (revision === this.#soundRevision) Object.assign(current, saved);
    } catch (e) {
      if (revision === this.#soundRevision) {
        Object.assign(current, previous);
        this.error = String(e);
      }
    } finally {
      --this.#soundWritesInFlight;
    }
  }

  #write<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.#writes.then(operation);
    this.#writes = result.catch(() => {});
    return result;
  }

  async updateDeveloper(patch: Partial<DeveloperSettings>): Promise<void> {
    const current = this.state?.developer;
    if (!current) return;
    const previous = { ...current };
    Object.assign(current, patch);
    try {
      Object.assign(current, await commands.updateDeveloperSettings({ ...previous, ...patch }));
    } catch (e) {
      Object.assign(current, previous);
      this.error = String(e);
    }
  }

  async updateShortcutBinding(
    action: ShortcutBinding["action"],
    accelerator: string,
  ): Promise<void> {
    const current = this.state?.shortcuts;
    if (!current) return;
    const previous = { ...current };
    const binding = current.bindings.find((b) => b.action === action);
    if (binding) binding.accelerator = accelerator;
    try {
      const result = await commands.updateShortcutsSettings(current);
      current.bindings = result.bindings;
    } catch (e) {
      Object.assign(current, previous);
      this.error = String(e);
    }
  }

  async resetShortcuts(bindings: ShortcutBinding[]): Promise<void> {
    const current = this.state?.shortcuts;
    if (!current) return;
    const previous = { ...current };
    current.bindings = bindings;
    try {
      const result = await commands.updateShortcutsSettings(current);
      current.bindings = result.bindings;
    } catch (e) {
      Object.assign(current, previous);
      this.error = String(e);
    }
  }
}

export const settingsStore = new SettingsStore();
