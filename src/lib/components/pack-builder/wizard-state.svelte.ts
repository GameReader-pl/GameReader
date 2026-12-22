import {
  commands,
  events,
  type ClipImportItem,
  type AudioImportOptions,
  type ClipImportOutcome,
  type ClipImportTimings,
  type AudioScanSummary,
  type TranscodeSummary,
  type UnmatchedClip,
  type CoverCrop,
  type CoverFormat,
  type ManifestRequirement,
  type ManifestSummary,
  type PackFolderSummary,
  type PackHookOverrides,
  type PackOcrOverrides,
  type PackSoundOverrides,
  type PackValidationReport,
  type Preset,
  type RoiPreset,
  type SubtitleEntryDto,
  type VoicePackSettings,
} from "#lib/bindings.ts";
import { validateRois } from "#lib/components/preset-editor/preset-builder.ts";
import {
  buildEntry,
  emptyDistributionForm,
  previewEntryJson,
  SEMVER_RE,
  validateDistribution,
  type DistributionForm,
} from "#lib/utils/index-entry.ts";

export type StepId =
  | "workspace"
  | "preset"
  | "subtitles"
  | "audio"
  | "manifest"
  | "cover"
  | "settings"
  | "validation"
  | "build";
export const STEPS: { id: StepId; label: string }[] = [
  { id: "workspace", label: "Projekt" },
  { id: "preset", label: "Preset OCR" },
  { id: "subtitles", label: "Napisy" },
  { id: "audio", label: "Audio" },
  { id: "manifest", label: "Manifest" },
  { id: "cover", label: "Okładka" },
  { id: "settings", label: "Ustawienia" },
  { id: "validation", label: "Walidacja" },
  { id: "build", label: "Budowa" },
];

const DEFAULT_LOCALE = "pl-PL";

export type ManifestFormState = {
  name: string;
  version: string;
  author: string;
  tts_engine: string;
  tts_voice: string;
  locale: string;
  description: string;
  requirements: ManifestRequirement[];
};

export function emptyManifestForm(): ManifestFormState {
  return {
    name: "",
    version: "",
    author: "",
    tts_engine: "",
    tts_voice: "",
    locale: DEFAULT_LOCALE,
    description: "",
    requirements: [],
  };
}

export type SettingsFormState = {
  soundEnabled: boolean;
  sound: PackSoundOverrides;
  ocrEnabled: boolean;
  ocr: PackOcrOverrides;
  hookEnabled: boolean;
  hook: PackHookOverrides;
};

export function emptySettingsForm(): SettingsFormState {
  return {
    soundEnabled: false,
    sound: {},
    ocrEnabled: false,
    ocr: {},
    hookEnabled: false,
    hook: {},
  };
}

export type BuildResult = {
  checksum: string;
  fileSizeBytes: number;
  outPath: string;
};

/** A cover picked in the file dialog but not yet written into the pack
 * folder. `crop` is `null` until the cropper reports its rectangle; the
 * backend then centre-crops. */
export type PendingCover = {
  sourcePath: string;
  format: CoverFormat;
  crop: CoverCrop | null;
};

export type BuildProgress = {
  done: number;
  total: number | null;
  filesDone: number;
  filesTotal: number;
};

function sectionHasValues(section: object): boolean {
  return Object.values(section).some((value) => value !== null && value !== undefined);
}

export function toVoicePackSettings(state: SettingsFormState): VoicePackSettings {
  const out: VoicePackSettings = {};
  if (state.soundEnabled && sectionHasValues(state.sound)) out.sound = state.sound;
  if (state.ocrEnabled && sectionHasValues(state.ocr)) out.ocr = state.ocr;
  if (state.hookEnabled && sectionHasValues(state.hook)) out.hook = state.hook;
  return out;
}

export function isSettingsEmpty(state: SettingsFormState): boolean {
  return !(
    (state.soundEnabled && sectionHasValues(state.sound)) ||
    (state.ocrEnabled && sectionHasValues(state.ocr)) ||
    (state.hookEnabled && sectionHasValues(state.hook))
  );
}

export class PackWizardState {
  stepIndex = $state(0);
  step = $derived(STEPS[this.stepIndex]!);

  // Furthest step the user has reached; lets them revisit any earlier step
  // freely while still gating forward progress one step at a time.
  furthestStep = $state(0);

  // Folder / workspace
  folderPath = $state<string | null>(null);
  folderSummary = $state<PackFolderSummary | null>(null);
  summaryError = $state<string | null>(null);
  /**
   * The author confirmed this is a HOOK-only pack that ships without
   * `preset.json`. Per-project and in-memory: it unlocks the Preset stage's
   * gate, and saving a preset or switching folders drops it again.
   */
  presetSkipped = $state(false);
  /** Preset edits not written yet. `goTo` persists them on step leave, like
   * every other stage; a failed write keeps them for the next visit. */
  pendingPreset = $state.raw<Preset | null>(null);
  presetError = $state<string | null>(null);

  stagePreset(preset: Preset | null): void {
    this.pendingPreset = preset;
    this.presetError = null;
  }

  async writePreset(preset: Preset): Promise<void> {
    if (!this.folderPath) throw new Error("Brak folderu projektu.");
    const { join } = await import("@tauri-apps/api/path");
    await commands.writeLocalPreset(preset, await join(this.folderPath, "preset.json"));
    this.pendingPreset = null;
    // Refreshes `has_preset`, which gates leaving the stage and feeds the
    // "Źródło dopasowania" checklist row.
    await this.loadFolderSummary();
    this.presetSkipped = false;
  }

  async #savePendingPreset(): Promise<boolean> {
    const preset = this.pendingPreset;
    // A HOOK-only pack was confirmed to ship without one.
    if (!preset || this.presetSkipped) return true;
    this.presetError = validateRois(preset.rois as RoiPreset[]);
    if (this.presetError) return false;
    try {
      await this.writePreset(preset);
      return true;
    } catch (e) {
      this.presetError = String(e);
      return false;
    }
  }

  // Subtitles
  //
  // `$state.raw`, not `$state`: a pack can hold 150k+ entries, and deep
  // `$state` lazily wraps every element (and every element's own props) in
  // its own reactive Proxy the first time something reads it. Reading the
  // *whole* array — which saving does, to hand it to `writePackSubtitles` —
  // used to force all 150k of those proxies into existence in one go, an
  // order of magnitude slower than plain array access. Rows never need
  // per-property reactivity: `VirtualList` only ever reads the visible
  // window, and every mutator below (including a single-row edit — see
  // `editSubtitle`) replaces the array wholesale, which is exactly what
  // `$state.raw` reacts to.
  subtitles = $state.raw<SubtitleEntryDto[]>([]);
  subtitlesLoaded = $state(false);
  subtitlesSaving = $state(false);
  subtitlesError = $state<string | null>(null);
  /** Set by every mutator below; cleared by a successful {@link saveSubtitles}.
   * Lives on the wizard rather than in `step-subtitles.svelte` because
   * {@link goTo} is what decides whether leaving the step needs to write. */
  subtitlesDirty = $state(false);
  /** Memoized once per `subtitles` reassignment so the rail, checklist and
   * step-audio's match count share one scan instead of each re-deriving it. */
  subtitlesWithTextCount = $derived.by(() => {
    let count = 0;
    for (const row of this.subtitles) if ((row.text ?? "").trim()) count += 1;
    return count;
  });

  // Audio clips
  //
  // A plain `Set` behind `$state.raw`, not a `SvelteSet` — same reasoning as
  // `subtitles` above. `SvelteSet.has(id)` creates a reactive source per
  // queried key and keeps it in an internal map for the set's lifetime, so
  // scrolling the Audio step's virtual list past 150k rows (each row calls
  // `has`) materializes 150k signals that are never released. Nothing here
  // wants per-key reactivity: every mutator below replaces the whole set,
  // which is exactly what `$state.raw` reacts to.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  clipIds = $state.raw<ReadonlySet<string>>(new Set());
  clipsLoaded = $state(false);
  /** `listPackClips` failed — readiness must not read that as "pack has 0 clips". */
  clipsReadFailed = $state(false);
  /** Memoized once per `subtitles`/`clipIds` reassignment — same sharing
   * rationale as {@link subtitlesWithTextCount}. */
  missingClipCount = $derived.by(() => {
    let count = 0;
    for (const row of this.subtitles) if (!this.clipIds.has(row.id)) count += 1;
    return count;
  });
  audioError = $state<string | null>(null);
  /**
   * Id of the clip currently previewing, or `null`. Lives here rather than in
   * `step-audio.svelte` because playback happens on the backend and ends on
   * its own: the `PackPreviewEnded` event clears this, and a component-local
   * flag would keep the row showing its stop button after the clip ran out.
   */
  previewingId = $state<string | null>(null);
  // Set while the backend is walking the picked folders. There is no total —
  // the walk discovers the count as it goes — so the UI renders this as an
  // indeterminate "found N" state. Without it, picking a large folder looked
  // like a frozen app.
  scanning = $state(false);
  scanProgress = $state<{ scanned: number; matched: number } | null>(null);
  // What the last scan found, and the paths that produced it, so the
  // Transkoduj button can re-run against the same selection.
  scanSummary = $state<AudioScanSummary | null>(null);
  pendingPaths = $state<string[]>([]);
  audioOptions = $state<AudioImportOptions>({
    mapping: "id",
    trim_silence: null,
  });
  audioTrimDefault = $state(true);
  /**
   * The reviewed plan came from the pack's own `audio/` folder rather than the
   * author's source selection, i.e. an in-place silence reprocess. It changes
   * how the step presents the plan and what unticking the box does.
   */
  reprocessingPack = $state(false);
  /**
   * Resolved „Usuń ciszę” state: an explicit author choice wins, otherwise the
   * format-aware default (on when the batch contains any non-Opus source, off
   * for Opus-only).
   *
   * The one case the format default cannot cover is a pack that *already*
   * contains clips and has not been scanned this session: those files are
   * Opus-only by construction (it is the import's only output format), so the
   * box starts unchecked. Showing it ticked over a batch the scan would never
   * touch is what made an explicit „Usuń ciszę” look like a no-op.
   */
  get trimSilence(): boolean {
    if (this.audioOptions.trim_silence !== null) return this.audioOptions.trim_silence;
    if (this.scanSummary === null && this.clipIds.size > 0) return false;
    return this.audioTrimDefault;
  }
  // Set only while audio is actually being converted.
  transcoding = $state(false);
  transcodeProgress = $state<{ done: number; total: number } | null>(null);
  lastTranscode = $state<TranscodeSummary | null>(null);
  // Files whose name matched no subtitle id, capped by the backend at
  // `UNMATCHED_SAMPLE_CAP`; `unmatchedTotal` is the true count.
  unmatched = $state<UnmatchedClip[]>([]);
  unmatchedTotal = $state(0);
  // Wall-clock timings of the most recent conversion. The backend prints a
  // matching summary to stdout; the UI shows the same numbers so the dev has
  // one consistent view.
  transcodeTimings = $state<ClipImportTimings | null>(null);
  /** The Preset stage is settled: a `preset.json` exists, leaving will write
   * one from the pending edits, or the author
   * confirmed a HOOK-only pack. */
  get presetResolved(): boolean {
    return (
      this.folderSummary?.has_preset === true || this.pendingPreset !== null || this.presetSkipped
    );
  }
  /** `true` while a stage is persisting on step leave. */
  get saving(): boolean {
    return this.subtitlesSaving || this.manifestSaving || this.settingsSaving || this.coverLoading;
  }
  /**
   * Clips a *reviewed* plan would still write. Non-zero means the author has
   * asked for work the wizard has not performed yet, so leaving the Audio
   * stage silently would discard an explicit choice (ticking „Usuń ciszę” and
   * pressing „Dalej” must not do nothing).
   */
  get pendingImportCount(): number {
    return this.scanSummary?.to_transcode ?? 0;
  }
  /** True while either phase is running — used to gate the step's controls. */
  get busy(): boolean {
    return this.scanning || this.transcoding;
  }

  // Manifest
  manifestForm = $state<ManifestFormState>(emptyManifestForm());
  savedManifestId = $state<string | null>(null);
  manifestSaving = $state(false);
  manifestError = $state<string | null>(null);

  // Cover
  coverLoading = $state(false);
  /**
   * Cover failures used to be written into `manifestError`, which the manifest
   * step also renders — a crop that failed on stage 5 surfaced as a metadata
   * error on stage 4. Keep them separate.
   */
  coverError = $state<string | null>(null);
  /**
   * Selection staged by the cover step as the author picks a file and adjusts
   * the crop. `goTo` persists it on step leave exactly like the other steps'
   * dirty state — without that, advancing with an unapplied selection dropped
   * it silently and the built pack shipped without a cover.
   */
  pendingCover = $state<PendingCover | null>(null);

  // Settings
  settingsForm = $state<SettingsFormState>(emptySettingsForm());
  settingsLoaded = $state(false);
  settingsSaving = $state(false);
  settingsError = $state<string | null>(null);

  // Validation
  validationReport = $state<PackValidationReport | null>(null);
  validating = $state(false);
  validationError = $state<string | null>(null);
  validationStartedAt = $state<number | null>(null);
  validationElapsedMs = $state<number | null>(null);
  validationTriggered = $state(false);
  validationProgress = $state<{ done: number; total: number } | null>(null);
  warningsAcknowledged = $state(false);

  // Build
  outPath = $state<string | null>(null);
  building = $state(false);
  buildError = $state<string | null>(null);
  buildProgress = $state<BuildProgress | null>(null);
  buildResult = $state<BuildResult | null>(null);

  // Distribution sheet (post-build)
  distributionForm = $state<DistributionForm>(emptyDistributionForm());
  freezeGeneratedAt = $state(false);
  // Memoized timestamp; freezeGeneratedAt drives rendering, not this cache.
  frozenGeneratedAt: string | null = null;

  #unlistenBuild: (() => void) | null = null;
  #unlistenValidation: (() => void) | null = null;
  #unlistenImport: (() => void) | null = null;
  #unlistenScan: (() => void) | null = null;
  #unlistenPreviewEnded: (() => void) | null = null;

  async next(): Promise<void> {
    if (this.stepIndex < STEPS.length - 1) {
      await this.goTo(STEPS[this.stepIndex + 1]!.id);
    }
  }

  async back(): Promise<void> {
    if (this.stepIndex > 0) {
      await this.goTo(STEPS[this.stepIndex - 1]!.id);
    }
  }

  async goTo(step: StepId): Promise<void> {
    if (this.busy) return;
    const nextIndex = STEPS.findIndex((candidate) => candidate.id === step);
    if (nextIndex < 0 || nextIndex === this.stepIndex) return;
    // Freely revisit any reached step; advance at most one step past the
    // furthest reached.
    if (nextIndex > this.furthestStep + 1 || nextIndex > this.stepIndex + 1) return;

    // Persist the step we're leaving. A failed save blocks *forward* motion —
    // the author must not carry unsaved work into the next stage — but it must
    // never trap them: going back or jumping to an earlier stage is always
    // allowed, and the stage's own error banner explains what to retry.
    const current = this.step.id;
    const movingForward = nextIndex > this.stepIndex;
    if (current === "preset" && !(await this.#savePendingPreset()) && movingForward) return;
    // A pack cannot proceed past this stage without a preset.json, even via a
    // stepper click that bypasses the "Dalej" button's `stageCanAdvance` check.
    if (current === "preset" && movingForward && !this.presetResolved) return;
    if (current === "subtitles" && !(await this.saveSubtitles()) && movingForward) return;
    if (current === "manifest" && !(await this.saveManifest()) && movingForward) return;
    if (current === "settings" && !(await this.saveSettings()) && movingForward) return;
    if (current === "cover" && !(await this.applyPendingCover()) && movingForward) return;
    // Leaving Audio forward *runs* the reviewed plan. The author approved those
    // numbers on the pre-import screen, and walking past it used to discard the
    // plan silently — ticking „Usuń ciszę” and pressing „Dalej” did nothing at
    // all. A failed import keeps them on the stage with the backend's reason.
    if (current === "audio" && movingForward && this.pendingImportCount > 0) {
      if (!(await this.runReviewedImport())) return;
    }

    this.stepIndex = nextIndex;
    if (nextIndex > this.furthestStep) this.furthestStep = nextIndex;

    if (step === "subtitles" && !this.subtitlesLoaded) await this.loadSubtitles();
    if (step === "audio" && !this.clipsLoaded) await this.loadClips();
    if (step === "settings" && !this.settingsLoaded) await this.loadSettings();
    if (step === "validation") {
      this.validationTriggered = true;
      // Re-entering validation is a deliberate act (the author pressed
      // „Sprawdź ponownie” or stepped back into it) and re-decoding a 150k
      // pack is expensive, so never start a second pass while one runs.
      if (!this.validating) await this.runValidation();
    }
  }

  attachListeners(): void {
    if (!this.#unlistenBuild) {
      events.packBuildProgress
        .listen((e) => {
          this.buildProgress = {
            done: Number(e.payload.done),
            total: e.payload.total == null ? null : Number(e.payload.total),
            filesDone: e.payload.files_done,
            filesTotal: e.payload.files_total,
          };
        })
        .then((un) => {
          this.#unlistenBuild = un;
        });
    }
    if (!this.#unlistenValidation) {
      events.packValidationProgress
        .listen((e) => {
          this.validationProgress = { done: e.payload.done, total: e.payload.total };
        })
        .then((un) => {
          this.#unlistenValidation = un;
        });
    }
    if (!this.#unlistenImport) {
      events.packImportProgress
        .listen((e) => {
          this.transcodeProgress = { done: e.payload.done, total: e.payload.total };
        })
        .then((un) => {
          this.#unlistenImport = un;
        });
    }
    if (!this.#unlistenScan) {
      events.packScanProgress
        .listen((e) => {
          this.scanProgress = { scanned: e.payload.scanned, matched: e.payload.matched };
        })
        .then((un) => {
          this.#unlistenScan = un;
        });
    }
    if (!this.#unlistenPreviewEnded) {
      events.packPreviewEnded
        .listen((e) => {
          // Only the clip still shown as playing may be cleared: a stop, or a
          // replay of a different row, has already moved the state on.
          if (this.previewingId === e.payload.id) this.previewingId = null;
        })
        .then((un) => {
          this.#unlistenPreviewEnded = un;
        });
    }
  }

  detachListeners(): void {
    this.#unlistenBuild?.();
    this.#unlistenBuild = null;
    this.#unlistenValidation?.();
    this.#unlistenValidation = null;
    this.#unlistenImport?.();
    this.#unlistenImport = null;
    this.#unlistenScan?.();
    this.#unlistenScan = null;
    this.#unlistenPreviewEnded?.();
    this.#unlistenPreviewEnded = null;
  }

  // -------- folder / workspace --------

  async setFolder(path: string): Promise<void> {
    if (path !== this.folderPath) {
      this.presetSkipped = false;
      this.stagePreset(null);
      this.clearSources();
      this.manifestForm = emptyManifestForm();
      this.savedManifestId = null;
      this.manifestError = null;
      this.settingsForm = emptySettingsForm();
      this.settingsLoaded = false;
      this.settingsError = null;
      this.folderSummary = null;
      this.pendingCover = null;
      this.subtitles = [];
      this.subtitlesLoaded = false;
      this.subtitlesError = null;
      this.subtitlesDirty = false;
      // eslint-disable-next-line svelte/prefer-svelte-reactivity
      this.clipIds = new Set();
      this.clipsLoaded = false;
      this.audioError = null;
      this.transcodeTimings = null;
    }
    this.folderPath = path;
    this.invalidateOutputs();
    await this.loadFolderSummary();
    // Cheap (stems only) — pre-warms the Audio step and its coverage count.
    await this.loadClips();
  }

  async loadFolderSummary(): Promise<void> {
    if (!this.folderPath) return;
    this.summaryError = null;
    try {
      const summary = await commands.readPackSummary(this.folderPath);
      this.folderSummary = summary;
      this.prefillManifestFromSummary();
    } catch (e) {
      this.summaryError = String(e);
      this.folderSummary = null;
    }
  }

  prefillManifestFromSummary(): void {
    const m = this.folderSummary?.manifest;
    if (!m) return;
    if (!this.manifestForm.name) this.manifestForm.name = m.name ?? "";
    if (!this.manifestForm.version) this.manifestForm.version = m.version ?? "";
    if (!this.manifestForm.author) this.manifestForm.author = m.author ?? "";
    if (!this.manifestForm.tts_engine) this.manifestForm.tts_engine = m.tts_engine ?? "";
    if (!this.manifestForm.tts_voice && m.tts_voice) this.manifestForm.tts_voice = m.tts_voice;
    if (!this.manifestForm.locale && m.locale) this.manifestForm.locale = m.locale;
    if (!this.manifestForm.description && m.description)
      this.manifestForm.description = m.description;
    if (this.manifestForm.requirements.length === 0 && m.requirements.length > 0) {
      this.manifestForm.requirements = m.requirements.map((r) => ({ ...r }));
    }
    if (m.id && !this.savedManifestId) this.savedManifestId = m.id;
  }

  // -------- subtitles --------

  async loadSubtitles(): Promise<void> {
    if (!this.folderPath) return;
    this.subtitlesError = null;
    try {
      this.subtitles = await commands.readPackSubtitles(this.folderPath);
      this.subtitlesLoaded = true;
      this.subtitlesDirty = false;
    } catch (e) {
      this.subtitlesError = String(e);
      this.subtitlesLoaded = true;
    }
  }

  async saveSubtitles(): Promise<boolean> {
    if (!this.folderPath) return false;
    // Serialize: a rail click during an in-flight save must not start a second
    // write whose completion order could rewind a newer edit.
    if (this.subtitlesSaving) return false;
    // `goTo` calls this on every departure from the step, so most calls have
    // nothing to write. At 150k rows an unconditional save costs a ~14 MB
    // `JSON.stringify` on the webview's main thread plus an 18 MB rewrite of
    // `subtitles.json` — but the expensive part is `invalidateOutputs()`,
    // which would discard a deep-validation report that took minutes to
    // produce merely because the user stepped back to look at the list.
    if (!this.subtitlesDirty) return true;
    this.subtitlesSaving = true;
    this.subtitlesError = null;
    try {
      await commands.writePackSubtitles(this.folderPath, this.subtitles);
      this.subtitlesDirty = false;
      this.clearSources();
      this.invalidateOutputs();
      return true;
    } catch (e) {
      this.subtitlesError = String(e);
      return false;
    } finally {
      this.subtitlesSaving = false;
    }
  }

  /** Replaces one row's `key` field (`id`, `text`, `text_pl`, …).
   *
   * `subtitles` is `$state.raw`, so it only reacts to whole-array
   * reassignment: the row and the array are both replaced. A shallow copy of
   * a 150k-entry array is a pointer copy per slot (~0.4 ms), nowhere near
   * the cost deep reactivity would add to every read of the array. */
  editSubtitle(index: number, key: string, value: string): void {
    const rows = this.subtitles;
    const row = rows[index];
    if (!row) return;
    const next = rows.slice();
    next[index] = { ...row, [key]: value };
    this.subtitles = next;
    this.subtitlesDirty = true;
  }

  /** Replace all rows from pasted plain text — one subtitle per line.
   * `language`: null/"" = `text`, "pl" = `text_pl`, "en" = `text_en`. */
  async applyLines(text: string, language: string | null = null): Promise<void> {
    this.subtitlesError = null;
    try {
      this.subtitles = await commands.subtitlesFromLines(
        text,
        language && language.trim() ? language : null,
      );
      this.subtitlesLoaded = true;
      this.subtitlesDirty = true;
    } catch (e) {
      this.subtitlesError = String(e);
    }
  }

  /** Replace all rows from an existing `.json`/`.txt` file on disk. */
  async applyFromFile(path: string): Promise<void> {
    this.subtitlesError = null;
    try {
      this.subtitles = await commands.readSubtitlesFile(path);
      this.subtitlesLoaded = true;
      this.subtitlesDirty = true;
    } catch (e) {
      this.subtitlesError = String(e);
    }
  }

  /** Replace all rows from pasted JSON (a `{ "entries": [...] }` document). */
  applyJson(text: string): void {
    this.subtitlesError = null;
    try {
      const parsed = JSON.parse(text) as { entries?: SubtitleEntryDto[] };
      const entries = Array.isArray(parsed.entries) ? parsed.entries : [];
      if (!Array.isArray(parsed.entries)) throw new Error("Brak listy entries.");
      this.subtitles = entries.map((entry) => {
        const texts = Object.fromEntries(
          Object.entries(entry).filter(
            ([key, value]) => key.startsWith("text_") && typeof value === "string",
          ),
        );
        return { ...texts, id: String(entry.id ?? ""), text: String(entry.text ?? "") };
      });
      this.subtitlesLoaded = true;
      this.subtitlesDirty = true;
    } catch (e) {
      this.subtitlesError = `Nieprawidłowy JSON: ${String(e)}`;
    }
  }

  addSubtitleRow(): void {
    const next = String(this.subtitles.length + 1).padStart(7, "0");
    this.subtitles = [...this.subtitles, { id: `subtitle_${next}`, text: "" }];
    this.subtitlesDirty = true;
  }

  removeSubtitleRow(index: number): void {
    this.subtitles = this.subtitles.filter((_, i) => i !== index);
    this.subtitlesDirty = true;
  }

  // -------- audio clips --------

  async loadClips(): Promise<void> {
    if (!this.folderPath) return;
    this.audioError = null;
    try {
      const stems = await commands.listPackClips(this.folderPath);
      // eslint-disable-next-line svelte/prefer-svelte-reactivity
      this.clipIds = new Set(stems);
      this.clipsLoaded = true;
      this.clipsReadFailed = false;
    } catch (e) {
      // Leaving `clipsLoaded` false keeps `goTo` from re-reading on every
      // arrival, while `clipsReadFailed` lets the readiness model say
      // "nie udało się odczytać" instead of claiming the pack has 0 clips.
      this.audioError = String(e);
      this.clipsReadFailed = true;
    }
  }

  /**
   * Walks `paths` and reports what a transcode would do, without converting
   * anything. Cheap (~1s even for 150k files), so picking a folder is always
   * responsive.
   *
   * The frontend deliberately never sees the file list. It used to receive
   * ~19MB of JSON paths, match them in JS, and send ~24MB of JSON items
   * straight back — matching is a set lookup the backend can do against
   * `subtitles.json`, which it already has on disk.
   */
  async scanSources(paths: string[]): Promise<AudioScanSummary | null> {
    if (!this.folderPath || paths.length === 0 || this.busy) return null;
    this.scanSummary = null;
    this.pendingPaths = paths;
    this.scanning = true;
    this.audioError = null;
    this.transcodeTimings = null;
    this.lastTranscode = null;
    this.scanProgress = { scanned: 0, matched: 0 };
    try {
      const summary = await commands.scanAudioSources(this.folderPath, paths, this.audioOptions);
      this.applyScan(summary);
      this.pendingPaths = paths;
      return summary;
    } catch (e) {
      // No plan survives a failed walk, so the paths that produced it go too.
      // Leaving them behind would make the next silence tick re-run the failing
      // scan instead of planning the in-place reprocess it asked for.
      this.pendingPaths = [];
      this.reprocessingPack = false;
      this.audioError = String(e);
      return null;
    } finally {
      this.scanning = false;
      this.scanProgress = null;
    }
  }

  /**
   * Converts everything the scan matched. Separate from {@link scanSources}
   * because the two differ by three orders of magnitude — walking a
   * 150k-file folder takes a second, converting it takes half an hour — and
   * fusing them made picking the wrong folder a thirty-minute commitment.
   */
  async transcodeSources(paths: string[]): Promise<TranscodeSummary | null> {
    if (
      !this.folderPath ||
      paths.length === 0 ||
      this.busy ||
      !this.scanSummary ||
      this.scanSummary.problems.length > 0
    )
      return null;
    const fingerprint = this.scanSummary.fingerprint;
    this.transcoding = true;
    this.scanning = true;
    this.audioError = null;
    this.transcodeTimings = null;
    this.scanProgress = { scanned: 0, matched: 0 };
    this.transcodeProgress = null;
    try {
      const summary = await commands.transcodeAudioSources(
        this.folderPath,
        paths,
        this.audioOptions,
        fingerprint,
      );
      this.applyScan(summary.scan);
      this.transcodeTimings = summary.timings;
      this.lastTranscode = summary;
      this.scanSummary = null;
      this.pendingPaths = [];
      this.reprocessingPack = false;
      if (summary.transcoded_ok > 0 || summary.transcoded_failed > 0) {
        await this.loadClips();
        this.invalidateOutputs();
      }
      return summary;
    } catch (e) {
      this.scanSummary = null;
      this.invalidateOutputs();
      await this.loadClips();
      this.audioError = String(e);
      return null;
    } finally {
      this.transcoding = false;
      this.scanning = false;
      this.transcodeProgress = null;
      this.scanProgress = null;
    }
  }

  /**
   * Runs the reviewed plan from `goTo` when the author leaves Audio forwards.
   * Returns `true` when navigation may proceed.
   *
   * A batch where *every* file failed is treated as a failure and keeps the
   * author on the stage: the backend reports per-item failures inside an `Ok`
   * summary, so returning `true` there would advance to Manifest with the
   * failure list only visible to someone who walked back.
   *
   * On failure the reviewed plan is rebuilt rather than merely remembered, so
   * the stage comes back to the numbers the author approved (and a working
   * „Skanuj ponownie”) instead of an in-place note describing a plan that no
   * longer exists.
   */
  async runReviewedImport(): Promise<boolean> {
    const paths = [...this.pendingPaths];
    const reprocess = this.reprocessingPack;
    const summary = await this.transcodeSources(paths);
    if (summary && summary.transcoded_ok === 0 && summary.transcoded_failed > 0) {
      this.audioError =
        "Nie udało się zaimportować żadnego pliku — szczegóły w sekcji „Ostatni import”.";
      return false;
    }
    if (summary) return true;

    // `transcodeSources` already reported why on `audioError`; the rebuild below
    // clears that field, so capture it and put it back afterwards — the author
    // needs the reason more than the refreshed numbers.
    const reason = this.audioError;
    this.reprocessingPack = reprocess;
    const rebuilt = await this.scanSources(paths);
    if (!rebuilt) this.reprocessingPack = false;
    if (reason) this.audioError = reason;
    return false;
  }

  /**
   * Applies a change to the batch options.
   *
   * `audioDir` is the pack's own `audio/` folder, supplied by the Audio step
   * (it is only needed when the pack already holds clips and no source files
   * are selected, so the change must be planned as an in-place reprocess).
   */
  async updateAudioOptions(options: AudioImportOptions, audioDir?: string): Promise<void> {
    if (this.busy) return;
    // Mapping is inert during an in-place reprocess (every clip already carries
    // its subtitle id, and the plan's fingerprint has to keep matching the
    // options it will be imported with), so it is pinned to `id` and a click on
    // the other mode leaves the reviewed plan untouched.
    const next: AudioImportOptions = this.reprocessingPack
      ? { ...options, mapping: "id" }
      : options;
    const changed =
      next.mapping !== this.audioOptions.mapping ||
      next.trim_silence !== this.audioOptions.trim_silence;
    this.audioOptions = next;
    if (!changed) return;

    if (this.pendingPaths.length > 0) {
      // Any real option change invalidates the reviewed plan, so rebuild it from
      // the same paths. Unticking silence on an in-place reprocess leaves
      // nothing to process, so that abandons the plan instead.
      if (this.reprocessingPack && next.trim_silence !== true) {
        this.abandonReprocess();
        return;
      }
      await this.scanSources(this.pendingPaths);
      return;
    }

    // No sources selected. Ticking „Usuń ciszę” over clips already in the pack
    // must still plan the reprocessing — otherwise the choice is a silent no-op
    // and „Dalej” advances with nothing processed.
    if (next.trim_silence === true && audioDir && this.clipIds.size > 0) {
      await this.reprocessPackClips(audioDir);
    }
  }

  /** Drops an in-place reprocess plan without touching the author's clips. */
  private abandonReprocess(): void {
    this.scanSummary = null;
    this.pendingPaths = [];
    this.reprocessingPack = false;
  }

  /**
   * Plans silence processing for the clips already in the pack.
   *
   * Takes the pack's own `audio/` directory as an argument rather than calling
   * the `path` plugin: that bridge is a Tauri `invoke`, which the wizard's pure
   * state has no business reaching for (and which unit tests cannot run). The
   * caller derives it from `folderPath` with `join`.
   *
   * ID mapping only: order pairing refuses sources inside the destination
   * folder, and every clip is already named after its subtitle id anyway.
   */
  async reprocessPackClips(audioDir: string): Promise<AudioScanSummary | null> {
    if (!this.folderPath || this.busy || this.clipIds.size === 0) return null;
    this.audioOptions = { ...this.audioOptions, mapping: "id" };
    this.reprocessingPack = true;
    return this.scanSources([audioDir]);
  }

  applyScan(summary: AudioScanSummary): void {
    this.scanSummary = summary;
    this.audioTrimDefault = summary.trim_silence;
    this.unmatched = summary.unmatched_sample;
    this.unmatchedTotal = summary.unmatched_total;
  }

  /**
   * Drops the reviewed plan and every choice that only made sense for it.
   *
   * Also the reset used when the wizard moves to a different pack: the batch
   * is different, so the silence choice returns to the automatic format-aware
   * default rather than carrying a stale tick from the previous folder (which
   * would show a box promising work the new plan never proposes).
   */
  clearSources(): void {
    this.scanSummary = null;
    this.pendingPaths = [];
    this.reprocessingPack = false;
    this.audioOptions = { mapping: this.audioOptions.mapping, trim_silence: null };
    this.audioTrimDefault = true;
    this.unmatched = [];
    this.unmatchedTotal = 0;
    this.lastTranscode = null;
    this.transcodeTimings = null;
  }

  /** Import/transcode source files into `audio/<id>.opus`. Returns per-item outcomes. */
  async importClips(items: ClipImportItem[]): Promise<ClipImportOutcome[]> {
    if (!this.folderPath || items.length === 0 || this.busy) return [];
    this.transcoding = true;
    this.audioError = null;
    this.transcodeTimings = null;
    this.transcodeProgress = { done: 0, total: items.length };
    try {
      const result = await commands.importPackClips(this.folderPath, items);
      // Deliberately no timing update: this path also serves single-file manual
      // unmatched assignments, and a 1-file cost must never become the ETA
      // for a whole pending batch.
      await this.loadClips();
      this.invalidateOutputs();
      return result.outcomes;
    } catch (e) {
      this.audioError = String(e);
      return [];
    } finally {
      this.transcoding = false;
      this.transcodeProgress = null;
    }
  }

  async removeClip(id: string): Promise<void> {
    if (!this.folderPath) return;
    this.audioError = null;
    try {
      await commands.removePackClip(this.folderPath, id);
      // eslint-disable-next-line svelte/prefer-svelte-reactivity
      const next = new Set(this.clipIds);
      next.delete(id);
      this.clipIds = next;
      this.invalidateOutputs();
    } catch (e) {
      this.audioError = String(e);
    }
  }

  async previewClip(id: string): Promise<void> {
    if (!this.folderPath) return;
    this.audioError = null;
    // Set before the await so the stop affordance appears immediately; the
    // backend's `PackPreviewEnded` event is what clears it at the clip's end.
    this.previewingId = id;
    try {
      await commands.previewPackClip(this.folderPath, id);
    } catch (e) {
      // Nothing is playing if the command failed, so release the row rather
      // than leaving it stuck on the stop button.
      if (this.previewingId === id) this.previewingId = null;
      this.audioError = String(e);
    }
  }

  async stopPreview(): Promise<void> {
    this.previewingId = null;
    try {
      await commands.stopPackPreview();
    } catch {
      /* best-effort */
    }
  }

  // -------- manifest --------

  validateManifest(): { field: string; message: string }[] {
    const errors: { field: string; message: string }[] = [];
    if (!this.manifestForm.name.trim()) {
      errors.push({ field: "name", message: "Nazwa jest wymagana" });
    }
    if (!this.manifestForm.version.trim()) {
      errors.push({ field: "version", message: "Wersja jest wymagana" });
    } else if (!SEMVER_RE.test(this.manifestForm.version.trim())) {
      errors.push({ field: "version", message: "Wersja musi być zgodna z semver" });
    }
    if (!this.manifestForm.author.trim()) {
      errors.push({ field: "author", message: "Autor jest wymagany" });
    }
    if (!this.manifestForm.tts_engine.trim()) {
      errors.push({ field: "tts_engine", message: "Silnik TTS jest wymagany" });
    }
    if (!this.manifestForm.locale.trim()) {
      errors.push({ field: "locale", message: "Język jest wymagany (BCP 47, np. pl-PL)" });
    }
    for (const r of this.manifestForm.requirements) {
      if (!r.name.trim() || !r.description.trim()) {
        errors.push({ field: "requirements", message: "Każde wymaganie musi mieć nazwę i opis" });
        break;
      }
      if (r.url && r.url.trim() && !/^https:\/\/\S+$/.test(r.url.trim())) {
        errors.push({
          field: "requirements",
          message: "URL wymagania musi zaczynać się od https://",
        });
        break;
      }
    }
    return errors;
  }

  async saveManifest(): Promise<boolean> {
    if (!this.folderPath) return false;
    if (this.manifestSaving) return false;
    const errors = this.validateManifest();
    if (errors.length > 0) {
      // Name the reason instead of failing silently: `goTo` aborts the move on
      // a false return, and without a message the stage's rail and „Dalej”
      // button would just look dead.
      this.manifestError = errors[0]!.message;
      return false;
    }
    this.manifestSaving = true;
    this.manifestError = null;
    try {
      const summary: ManifestSummary = await commands.writePackManifest(this.folderPath, {
        name: this.manifestForm.name.trim(),
        version: this.manifestForm.version.trim(),
        author: this.manifestForm.author.trim(),
        tts_engine: this.manifestForm.tts_engine.trim(),
        tts_voice: this.manifestForm.tts_voice.trim() || null,
        locale: this.manifestForm.locale.trim() || null,
        description: this.manifestForm.description.trim() || null,
        requirements: this.manifestForm.requirements
          .filter((r) => r.name.trim() && r.description.trim())
          .map((r) => ({
            name: r.name.trim(),
            description: r.description.trim(),
            url: r.url?.trim() || null,
          })),
      });
      this.savedManifestId = summary.id;
      if (this.folderSummary) {
        this.folderSummary = { ...this.folderSummary, manifest: summary };
      }
      this.invalidateOutputs();
      return true;
    } catch (e) {
      this.manifestError = String(e);
      return false;
    } finally {
      this.manifestSaving = false;
    }
  }

  /** Stages (or clears) the picked-but-unapplied cover selection. No disk
   * write happens here — the write is `setCover`, run either by the explicit
   * "Zastosuj" button or by {@link goTo} when the author leaves the step. */
  stageCover(
    sourcePath: string | null,
    format: CoverFormat = "Jpeg",
    crop: CoverCrop | null = null,
  ): void {
    this.pendingCover = sourcePath ? { sourcePath, format, crop } : null;
  }

  /** Writes the staged selection into the pack folder. Used by `goTo` on step
   * leave; a `null` staged selection means there is nothing to persist. */
  private async applyPendingCover(): Promise<boolean> {
    const pending = this.pendingCover;
    if (!pending) return true;
    return this.setCover(pending.sourcePath, pending.format, pending.crop);
  }

  /** Sets or removes the pack's cover image.
   *
   * `sourcePath` is the absolute disk path to the source image; `format`
   * chooses JPEG/PNG output. `crop` is the source-pixel rectangle chosen in
   * the cover cropper; when `null` the backend centre-crops to 460×215.
   *
   * When `sourcePath` is `null`, every cover candidate is removed. */
  async setCover(
    sourcePath: string | null,
    format: CoverFormat = "Jpeg",
    crop: CoverCrop | null = null,
  ): Promise<boolean> {
    if (!this.folderPath) return false;
    this.coverLoading = true;
    this.coverError = null;
    try {
      await commands.setPackCover(this.folderPath, sourcePath, format, crop);
      // The selection is materialized in the pack folder (or explicitly
      // removed) — it must not be re-applied by the next step leave.
      this.pendingCover = null;
      await this.loadFolderSummary();
      this.invalidateOutputs();
      return true;
    } catch (e) {
      this.coverError = String(e);
      return false;
    } finally {
      this.coverLoading = false;
    }
  }

  // -------- settings --------

  async loadSettings(): Promise<void> {
    if (!this.folderPath) return;
    try {
      const existing = await commands.readPackSettings(this.folderPath);
      this.settingsForm = settingsFromPackSettings(existing);
      this.settingsLoaded = true;
      this.settingsError = null;
    } catch (e) {
      // Deliberately NOT marked as loaded: the form still holds defaults, and
      // leaving the step would write those defaults over the pack's real
      // settings.json. Staying unloaded keeps `goTo` from saving until a
      // successful read (or an explicit retry) has replaced the form.
      this.settingsError = String(e);
    }
  }

  async saveSettings(): Promise<boolean> {
    if (!this.folderPath) return false;
    if (this.settingsSaving) return false;
    // Never persist a form that was never successfully read — that path turns
    // a transient read failure into silent data loss.
    if (!this.settingsLoaded) {
      this.settingsError =
        "Nie wczytano ustawień voicepacka — nie zapisano, aby nie nadpisać pliku.";
      return false;
    }
    this.settingsSaving = true;
    this.settingsError = null;
    try {
      await commands.writePackSettings(this.folderPath, toVoicePackSettings(this.settingsForm));
      if (this.folderSummary) {
        this.folderSummary = {
          ...this.folderSummary,
          has_settings: !isSettingsEmpty(this.settingsForm),
        };
      }
      this.invalidateOutputs();
      return true;
    } catch (e) {
      this.settingsError = String(e);
      return false;
    } finally {
      this.settingsSaving = false;
    }
  }

  private invalidateOutputs(): void {
    this.validationReport = null;
    this.validationError = null;
    this.validationElapsedMs = null;
    this.validationTriggered = false;
    this.validationProgress = null;
    this.warningsAcknowledged = false;
    this.buildResult = null;
    this.buildError = null;
    this.buildProgress = null;
  }

  async runValidation(): Promise<void> {
    if (!this.folderPath) return;
    // Re-decoding a 150k-clip pack is expensive and has no cancel; a second
    // concurrent pass would double the cost for no new information.
    if (this.validating) return;
    this.validating = true;
    this.validationError = null;
    // Clear every result before asking again so a failed run does not leave
    // a previous successful run gating the Build step.
    this.validationReport = null;
    this.validationElapsedMs = null;
    this.validationProgress = null;
    this.warningsAcknowledged = false;
    this.validationStartedAt = performance.now();
    this.validationTriggered = true;
    try {
      const report = await commands.validatePackDir(this.folderPath);
      this.validationReport = report;
      this.validationElapsedMs = Math.round(performance.now() - this.validationStartedAt);
    } catch (e) {
      this.validationError = String(e);
    } finally {
      this.validating = false;
    }
  }

  // -------- build --------

  async build(outPath: string): Promise<void> {
    if (!this.folderPath) return;
    this.buildError = null;
    this.buildResult = null;
    this.buildProgress = { done: 0, total: null, filesDone: 0, filesTotal: 0 };
    this.building = true;
    try {
      const { checksum, file_size_bytes } = await commands.buildPack(this.folderPath, outPath);
      this.buildResult = { checksum, fileSizeBytes: file_size_bytes, outPath };
      this.outPath = outPath;
    } catch (e) {
      this.buildError = String(e);
    } finally {
      this.building = false;
    }
  }

  // -------- distribution sheet --------

  distributionErrors(): { field: string; message: string }[] {
    return validateDistribution(this.distributionForm, this.buildResult !== null);
  }

  entryPreview(generatedAt: string): string {
    if (!this.buildResult) return "";
    if (!this.savedManifestId || !this.folderSummary?.manifest) return "";
    const manifest = this.folderSummary.manifest;
    const result = buildEntry(
      manifest,
      {
        has_preset: this.validationReport?.has_preset ?? this.folderSummary.has_preset,
        has_plugin: this.validationReport?.has_plugin ?? this.folderSummary.has_plugin,
      },
      this.distributionForm,
      this.buildResult.fileSizeBytes,
      this.buildResult.checksum,
    );
    if (!result.ok) return "";
    return previewEntryJson(result.entry, generatedAt);
  }

  generatedAt(): string {
    if (this.freezeGeneratedAt) {
      if (!this.frozenGeneratedAt) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity
        this.frozenGeneratedAt = new Date().toISOString();
      }
      return this.frozenGeneratedAt;
    }
    // eslint-disable-next-line svelte/prefer-svelte-reactivity
    return new Date().toISOString();
  }

  // -------- reset --------

  resetForNewPack(): void {
    this.folderPath = null;
    this.folderSummary = null;
    this.summaryError = null;
    this.presetSkipped = false;
    this.stagePreset(null);
    this.furthestStep = 0;
    this.subtitles = [];
    this.subtitlesLoaded = false;
    this.subtitlesError = null;
    this.subtitlesDirty = false;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity
    this.clipIds = new Set();
    this.clipsLoaded = false;
    this.clipsReadFailed = false;
    this.audioError = null;
    // The audio step's review state belongs to the old project; leaving it set
    // re-opened the "new" pack with the previous folder's scan result,
    // unmatched list and import options.
    this.pendingPaths = [];
    this.scanSummary = null;
    this.scanProgress = null;
    this.scanning = false;
    this.transcoding = false;
    this.unmatched = [];
    this.unmatchedTotal = 0;
    this.lastTranscode = null;
    this.transcodeProgress = null;
    this.transcodeTimings = null;
    this.audioOptions = { mapping: "id", trim_silence: null };
    this.audioTrimDefault = true;
    this.reprocessingPack = false;
    this.manifestForm = emptyManifestForm();
    this.savedManifestId = null;
    this.manifestError = null;
    this.coverLoading = false;
    this.coverError = null;
    this.pendingCover = null;
    this.settingsForm = emptySettingsForm();
    this.settingsLoaded = false;
    this.settingsError = null;
    this.validationReport = null;
    this.validationError = null;
    this.validationElapsedMs = null;
    this.validationTriggered = false;
    this.validationProgress = null;
    this.warningsAcknowledged = false;
    this.outPath = null;
    this.buildResult = null;
    this.buildError = null;
    this.buildProgress = null;
    this.distributionForm = emptyDistributionForm();
    this.freezeGeneratedAt = false;
    this.frozenGeneratedAt = null;
    this.stepIndex = 0;
  }
}

function settingsFromPackSettings(settings: VoicePackSettings | null): SettingsFormState {
  const state = emptySettingsForm();
  if (!settings) return state;
  if (settings.sound) {
    state.soundEnabled = true;
    state.sound = { ...settings.sound };
  }
  if (settings.ocr) {
    state.ocrEnabled = true;
    state.ocr = { ...settings.ocr };
  }
  if (settings.hook) {
    state.hookEnabled = true;
    state.hook = { ...settings.hook };
  }
  return state;
}
