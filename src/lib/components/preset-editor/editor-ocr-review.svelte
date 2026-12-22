<script lang="ts">
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import { Button } from "$lib/components/ui/button/index.js";
  import OcrReadPanel from "./ocr-read-panel.svelte";
  import type { SectionId } from "./editor-sections";
  import { repairFor } from "./frame-outcome";
  import type { PresetEditorState } from "./preset-editor-state.svelte";

  type Props = {
    editor: PresetEditorState;
    /** The section a repair or the author pointed at. */
    section: SectionId | null;
    onSection: (section: SectionId) => void;
    /** Off while the verdict beside the read already offers the same fix. */
    showRepair?: boolean;
  };
  let { editor, section, onSection, showRepair = true }: Props = $props();

  const repair = $derived.by(() => {
    const result = editor.ocrResult;
    // Lines the filters drop beside a subtitle that was read are the goal.
    if (!showRepair || !result || result.recognized.length > 0) return null;
    const found = repairFor({
      blocked: result.signal_blocked,
      reason: result.rejected_reason,
      appearanceRejected: (result.appearance_rejected ?? []).length > 0,
    });
    // The controls that fix it are already on screen.
    return found?.section === section ? null : found;
  });

  const canRead = $derived(editor.activeFrame !== null && editor.activeRoiPreset !== null);
  const emptyMessage = $derived.by(() => {
    if (!editor.activeRoiPreset) return "Dodaj obszar napisów.";
    return editor.areaUnplaced
      ? "Przeciągnij po zrzucie, aby objąć napis ramką."
      : "Zaznacz pod zrzutem, czy widać napis, i odczytaj tekst. Aplikacja oceni wynik.";
  });
</script>

<OcrReadPanel
  loading={editor.ocrLoading}
  result={editor.ocrResult}
  error={editor.ocrError}
  {canRead}
  {emptyMessage}
  multiLine={editor.activeRoiPreset?.multi_line != null}
  confidenceThreshold={editor.ocrSettings.confidence_threshold}
  signalGate={editor.activeRoiPreset?.signal_detection ?? undefined}
  onReadOcr={() => void editor.runOcr()}
  onLearnLine={(measured) => {
    editor.learnLineAppearance(editor.activeRoiIdx, measured);
    void editor.runOcr();
  }}
>
  {#snippet actions()}
    {#if repair}
      {@const target = repair.section}
      <Button variant="ghost" size="sm" onclick={() => onSection(target)}>
        {repair.label}
        <ArrowRight />
      </Button>
    {/if}
  {/snippet}
</OcrReadPanel>
