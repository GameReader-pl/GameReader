<script lang="ts">
  import EditorRoiList from "./editor-roi-list.svelte";
  import type { SectionId } from "./editor-sections";
  import type { PresetEditorState } from "./preset-editor-state.svelte";
  import { roiReferenceArea } from "./signal-detection-model";
  import VerifyResultsPanel from "./verify-results-panel.svelte";

  type Props = {
    editor: PresetEditorState;
    /** Opens a section; `control` is a `data-repair-target` to bring into view. */
    onSection: (section: SectionId, control?: string) => void;
    onAddShots: () => void;
  };
  let { editor, onSection, onAddShots }: Props = $props();

  const roi = $derived(editor.activeRoiPreset);
  const blocker = $derived.by(() => {
    if (editor.frames.length === 0) return "Najpierw wczytaj zrzuty z gry.";
    return roi ? null : "Najpierw dodaj obszar napisów.";
  });
</script>

<div class="grid gap-5">
  <p class="text-foreground-muted text-sm text-pretty">
    Test czyta każdy zrzut i porównuje wynik z Twoją odpowiedzią, czy widać na nim napis.
  </p>
  <EditorRoiList {editor} />
  <VerifyResultsPanel
    results={editor.verifyResults}
    progress={editor.verifyProgress}
    verifying={editor.verifyingAll}
    stale={editor.verifyStale}
    {blocker}
    mask={roi?.signal_detection ?? null}
    labels={editor.frameLabels}
    roiArea={roi ? roiReferenceArea(roi, editor.activeFrame) : null}
    {roi}
    {onAddShots}
    onRun={() => void editor.verifyAll()}
    onSelectFrame={(frameId) => editor.setActiveFrame(frameId)}
    onLabel={(frameId, label) => editor.setFrameLabel(frameId, label)}
    onApplySuggestion={(suggestion) => editor.applyMaskTuning(editor.activeRoiIdx, suggestion)}
    onRepair={(frameId, section, control) => {
      editor.setActiveFrame(frameId);
      onSection(section, control);
    }}
    onSetUiScale={(uiScale) => editor.setRoiUiScale(editor.activeRoiIdx, uiScale)}
  />
</div>
