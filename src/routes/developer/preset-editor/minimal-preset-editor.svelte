<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { beforeNavigate, goto } from "$app/navigation";
  import { open as openFileDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
  import { settingsStore } from "#lib/stores/settings.svelte.ts";
  import { commands } from "#lib/bindings.ts";
  import type { OcrSettings, Preset } from "#lib/bindings.ts";
  import { PresetEditorState } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";
  import { buildPreset, validateRois } from "#lib/components/preset-editor/preset-builder.ts";
  import ConfirmDialog from "#lib/components/pack-builder/confirm-dialog.svelte";
  import { success } from "#lib/stores/toast.svelte.ts";
  import { unsavedWork } from "#lib/stores/unsaved-work.svelte.ts";
  import PresetEditorWorkspace from "#lib/components/preset-editor/preset-editor-workspace.svelte";

  interface Props {
    /** Document title + `<svelte:head>` title. */
    title?: string;
    /** Preloaded on mount instead of the blank single-ROI default — used by
     *  the per-pack ROI editor to start from the pack's effective preset. */
    initialPreset?: Preset | null;
    /** Drives the preview's thresholds when set — the per-pack ROI editor
     *  passes the pack's effective `OcrSettings` instead of the global one. */
    ocrSettingsOverride?: OcrSettings | null;
    /** Replaces the file-dialog save flow. `null` keeps the dev editor's
     *  save-to-file-via-dialog behaviour. */
    onSave?: ((preset: Preset) => Promise<void>) | null;
    /** Replaces the file-dialog load flow. Only consulted when `showLoad`
     *  is `true`. */
    onLoad?: (() => Promise<void>) | null;
    /** Whether the "Wczytaj" button is shown at all — `false` for the
     *  per-pack editor now shows it so a shared `preset.json` can be imported. */
    showLoad?: boolean;
    /** Whether the "Eksportuj" button is shown — writes the editor's current
     *  ROIs to a `preset.json` the user can share, independently of `onSave`. */
    showExport?: boolean;
    /** What happens to the preset after saving, shown on the last step. */
    saveHint?: string;
    /** Shown in a box smaller than the window: full screen gets a label. */
    embedded?: boolean;
    /** Unsaved settings from an earlier visit, applied over `initialPreset`. */
    draft?: Preset | null;
    /** Receives the unsaved settings on every change, `null` when all is saved. */
    onDraft?: ((preset: Preset | null) => void) | null;
  }

  let {
    title = "Edytor presetów",
    initialPreset = null,
    ocrSettingsOverride = null,
    onSave = null,
    onLoad = null,
    showLoad = true,
    showExport = false,
    saveHint = "Zapisz plik preset.json w folderze paczki głosowej. Paczkę złożysz w Generatorze voicepacka.",
    embedded = false,
    draft = null,
    onDraft = null,
  }: Props = $props();

  const editor = new PresetEditorState(() => ocrSettingsOverride);

  let saving = $state(false);
  let loading = $state(false);
  let importingFrames = $state(false);
  let saveError = $state<string | null>(null);

  // `roiPresets` also depends on the screenshot being viewed, which is not an edit.
  const currentKey = $derived(JSON.stringify(editor.roisForCanvas));
  /** What the author would get back by opening the editor again. */
  let cleanKey = $state(JSON.stringify(editor.roisForCanvas));
  let savedKey = $state<string | null>(null);
  const dirty = $derived(currentKey !== cleanKey);
  $effect(() => (dirty ? unsavedWork.hold() : undefined));

  // One-shot: `initialPreset` seeds the editor's starting state, it is not
  // meant to be watched — an `$effect` here would re-fire (and clobber
  // in-progress edits) on any later reactive read of the prop, which is
  // what caused an update-depth-exceeded loop on the per-pack ROI route.
  onMount(() => {
    const pending = draft;
    if (initialPreset) void editor.loadPreset(initialPreset, "voicepack");
    cleanKey = currentKey;
    editor.resetHistory();
    if (pending) void editor.loadPreset(pending, "voicepack");
    mounted = true;
  });

  let mounted = $state(false);
  $effect(() => {
    if (!mounted) return;
    const pending = dirty ? buildPreset({ rois: editor.roiPresets }) : null;
    untrack(() => onDraft?.(pending));
  });

  let leaveTo = $state<URL | null>(null);
  let leaving = false;
  beforeNavigate((navigation) => {
    // `saving`: the per-pack editor returns to the settings from inside its save.
    if (!dirty || leaving || saving || navigation.willUnload || !navigation.to) return;
    navigation.cancel();
    leaveTo = navigation.to.url;
  });

  function leave() {
    if (!leaveTo) return;
    leaving = true;
    void goto(leaveTo);
  }

  $effect(() => {
    if (!settingsStore.loaded && !settingsStore.loading) {
      void settingsStore.load();
    }
  });

  async function importFrames() {
    if (importingFrames || saving || loading) return;
    importingFrames = true;
    saveError = null;
    try {
      const paths = await openFileDialog({
        multiple: true,
        filters: [{ name: "Zrzuty z gry", extensions: ["png", "jpg", "jpeg", "bmp", "webp"] }],
      });
      if (paths?.length) await editor.addFramesFromFiles(paths);
    } catch (e) {
      saveError = "Nie udało się wczytać zrzutów. " + String(e);
    } finally {
      importingFrames = false;
    }
  }

  async function save(exportOnly = false) {
    if (saving || loading || importingFrames) return;
    saveError = null;
    const rois = editor.roiPresets;
    const roisErr = validateRois(rois);
    if (roisErr) {
      saveError = roisErr;
      return;
    }

    const preset = buildPreset({ rois });
    const key = currentKey;
    saving = true;
    try {
      if (onSave && !exportOnly) {
        await onSave(preset);
        cleanKey = savedKey = key;
      } else {
        const path = await saveDialog({
          defaultPath: "preset.json",
          filters: [{ name: "Preset", extensions: ["json"] }],
        });
        if (path) {
          await commands.writeLocalPreset(preset, path);
          success(exportOnly ? "Wyeksportowano preset" : "Zapisano preset", path);
          if (!exportOnly) cleanKey = savedKey = key;
        }
      }
    } catch (e) {
      saveError = String(e);
    } finally {
      saving = false;
    }
  }

  async function load() {
    if (saving || loading || importingFrames) return;
    saveError = null;
    loading = true;
    try {
      if (onLoad) {
        await onLoad();
      } else {
        const path = await openFileDialog({
          multiple: false,
          filters: [{ name: "Preset", extensions: ["json"] }],
        });
        if (!path) return;
        const preset = await commands.readLocalPreset(path);
        await editor.loadPreset(preset, path.split(/[/\\]/).pop() ?? path);
      }
      cleanKey = currentKey;
      savedKey = null;
    } catch (e) {
      saveError = String(e);
    } finally {
      loading = false;
    }
  }

  onDestroy(() => editor.destroy());
</script>

<svelte:head>
  <title>{title} · GameReader</title>
</svelte:head>

<PresetEditorWorkspace
  {editor}
  {title}
  {saveHint}
  {embedded}
  {saveError}
  {dirty}
  saved={savedKey === currentKey}
  {showLoad}
  {showExport}
  {saving}
  {loading}
  onSavePreset={() => void save()}
  onExportPreset={() => void save(true)}
  onLoadPreset={() => void load()}
  {importingFrames}
  onImportFrames={() => void importFrames()}
/>

<ConfirmDialog
  open={leaveTo !== null}
  onOpenChange={(open) => {
    if (!open) leaveTo = null;
  }}
  title="Wyjść bez zapisywania?"
  description="Zmiany w presecie nie są zapisane. Po wyjściu przepadną razem z wczytanymi zrzutami."
  confirmLabel="Wyjdź bez zapisywania"
  cancelLabel="Zostań"
  onConfirm={leave}
/>
