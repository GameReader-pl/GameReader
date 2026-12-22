import { commands } from "#lib/bindings.ts";
import { debounce } from "#lib/utils/debounce.ts";
import type {
  HookMatchStrategy,
  PackOcrOverrides,
  PackOverrideSection,
  PackSettingsView,
  PackSoundOverrides,
  Preset,
  VoicePackId,
  VoicePackSettings,
} from "#lib/bindings.ts";

const DEBOUNCE_MS = 500;

class PackOverridesStore {
  view = $state<PackSettingsView | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);

  #packId: VoicePackId | null = null;
  #pending: VoicePackSettings | null = null;
  #revision = 0;
  #writes: Promise<unknown> = Promise.resolve();
  #debounce = debounce<[VoicePackSettings]>(() => void this.#flush(), DEBOUNCE_MS);

  async load(packId: VoicePackId): Promise<void> {
    this.#debounce.cancel();
    void this.#flush();
    const revision = ++this.#revision;
    this.#packId = packId;
    this.view = null;
    this.loading = true;
    this.error = null;
    try {
      await this.#writes;
      const view = await commands.getPackSettingsView(packId);
      if (revision === this.#revision) this.view = view;
    } catch (e) {
      if (revision === this.#revision) this.error = String(e);
    } finally {
      if (revision === this.#revision) this.loading = false;
    }
  }

  #draft(): VoicePackSettings {
    return this.view ? { ...this.view.user } : {};
  }

  queueSound(patch: Partial<PackSoundOverrides>): void {
    this.previewSound(patch);
    if (!this.view) return;
    this.#pending = this.#draft();
    this.#debounce.call(this.#pending);
  }

  previewSound(patch: Partial<PackSoundOverrides>): void {
    if (!this.view) return;
    ++this.#revision;
    const draft = this.#draft();
    draft.sound = { ...(draft.sound ?? {}), ...patch };
    this.view = {
      ...this.view,
      user: draft,
      effective_sound: { ...this.view.effective_sound, ...previewValues(patch) },
    };
  }

  queueOcr(patch: Partial<PackOcrOverrides>): void {
    this.previewOcr(patch);
    if (!this.view) return;
    this.#pending = this.#draft();
    this.#debounce.call(this.#pending);
  }

  previewOcr(patch: Partial<PackOcrOverrides>): void {
    if (!this.view) return;
    ++this.#revision;
    const draft = this.#draft();
    draft.ocr = { ...(draft.ocr ?? {}), ...patch };
    this.view = {
      ...this.view,
      user: draft,
      effective_ocr: { ...this.view.effective_ocr, ...previewValues(patch) },
    };
  }

  async setHookMatchStrategy(matchStrategy: HookMatchStrategy | null): Promise<void> {
    if (!this.view) return;
    ++this.#revision;
    this.#debounce.cancel();
    this.#pending = null;
    const draft = this.#draft();
    draft.hook = matchStrategy ? { match_strategy: matchStrategy } : null;
    await this.#save(draft);
  }

  async #flush(): Promise<void> {
    const pending = this.#pending;
    if (!pending) return;
    this.#pending = null;
    await this.#save(pending);
  }

  async #save(settings: VoicePackSettings): Promise<void> {
    const packId = this.#packId;
    if (!packId) return;
    const revision = this.#revision;
    try {
      const view = await this.#write(() => commands.updatePackSettingsOverride(packId, settings));
      if (revision === this.#revision) this.view = view;
    } catch (e) {
      if (revision === this.#revision) this.error = String(e);
    }
  }

  async savePreset(preset: Preset): Promise<void> {
    const packId = this.#packId;
    if (!packId) return;
    this.#debounce.cancel();
    void this.#flush();
    const revision = ++this.#revision;
    try {
      await this.#write(() => commands.updatePackPresetOverride(packId, preset));
      const view = await commands.getPackSettingsView(packId);
      if (revision === this.#revision) this.view = view;
    } catch (e) {
      if (revision === this.#revision) this.error = String(e);
      throw e;
    }
  }

  async reset(section: PackOverrideSection): Promise<void> {
    const packId = this.#packId;
    if (!packId) return;
    this.#debounce.cancel();
    if (section !== "all") void this.#flush();
    this.#pending = null;
    const revision = ++this.#revision;
    this.error = null;
    try {
      const view = await this.#write(() => commands.resetPackOverrides(packId, section));
      if (revision === this.#revision) this.view = view;
    } catch (e) {
      if (revision === this.#revision) this.error = String(e);
    } finally {
      if (revision === this.#revision) this.loading = false;
    }
  }

  flush(): void {
    this.#debounce.flush();
  }

  #write<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.#writes.then(operation);
    this.#writes = result.catch(() => {});
    return result;
  }
}

export const packOverridesStore = new PackOverridesStore();

// Only persistence is debounced: controls consume these values while dragging.
// Null clears an override; the backend resolves its inherited value on save.
function previewValues<T extends object>(patch: T): { [K in keyof T]?: NonNullable<T[K]> } {
  return Object.fromEntries(Object.entries(patch).filter(([, value]) => value != null)) as {
    [K in keyof T]?: NonNullable<T[K]>;
  };
}
