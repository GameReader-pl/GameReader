<script lang="ts">
  import EditorRoiList from "./editor-roi-list.svelte";
  import { EDITOR_SECTIONS, sectionSummary, type SectionId } from "./editor-sections";
  import InspectorSection from "./inspector-section.svelte";
  import SectionGuide from "./section-guide.svelte";
  import RoiBasicControls from "./roi-basic-controls.svelte";
  import SignalDetectionControls from "./signal-detection-controls.svelte";
  import CenterLineControls from "./center-line-controls.svelte";
  import LineAppearanceControls from "./line-appearance-controls.svelte";
  import PxReferenceNote from "./px-reference-note.svelte";
  import MultiLineControls from "./multi-line-controls.svelte";
  import SpeakerLabelControls from "./speaker-label-controls.svelte";
  import PipelineBuilder from "./pipeline-builder.svelte";
  import type { PresetEditorState, SamplingList } from "./preset-editor-state.svelte";
  import { roiReferenceArea } from "./signal-detection-model";
  import { roiPixelSize } from "./pixel-share";
  import type { RoiPreset, SubtitleSignal } from "#lib/bindings.ts";

  type Props = {
    editor: PresetEditorState;
    /** The section a repair or the author pointed at; all are always open. */
    section: SectionId | null;
    onSection?: (section: SectionId | null) => void;
    /** An image operation changed, so its effect is worth looking at. */
    onImageEdit?: () => void;
    /** The canvas shows the mask; the toolbar switches the same view. */
    showMask?: boolean;
    onShowMask?: (show: boolean) => void;
    /** Show only `section`, as one page, instead of every column. */
    single?: boolean;
  };
  let {
    editor,
    section,
    onSection,
    onImageEdit,
    showMask = false,
    onShowMask,
    single = false,
  }: Props = $props();

  function editImage(change: () => void) {
    change();
    onImageEdit?.();
  }

  // The "saved from the frame" confirmation belongs to the ROI it was written to.
  const recentSampleForActiveRoi = $derived(
    editor.recentSample?.roiIdx === editor.activeRoiIdx ? editor.recentSample : null,
  );

  function setMatchPreview(signal: SubtitleSignal | null) {
    editor.setMatchPreview(signal ? { roiIdx: editor.activeRoiIdx, signal } : null);
  }

  const activeRoiArea = $derived(
    editor.activeRoiPreset ? roiReferenceArea(editor.activeRoiPreset, editor.activeFrame) : null,
  );

  // The ROI's crop on the screenshot being viewed: pixel thresholds are typed
  // and shown on it.
  const activeRoiSize = $derived(
    editor.activeRoiPreset ? roiPixelSize(editor.activeRoiPreset, editor.activeFrame) : null,
  );

  function samplingIdxFor(list: SamplingList): number | null {
    const sampling = editor.signalSampling;
    return sampling && sampling.roiIdx === editor.activeRoiIdx && sampling.list === list
      ? sampling.signalIdx
      : null;
  }
</script>

{#snippet controls(id: SectionId, roi: RoiPreset)}
  {#if id === "area"}
    <RoiBasicControls
      {roi}
      frameWidth={editor.activeFrame?.width ?? 0}
      frameHeight={editor.activeFrame?.height ?? 0}
      onNameChange={(v) => editor.updateRoiName(editor.activeRoiIdx, v)}
      onRectChange={(rect) => editor.updateRoiRect(editor.activeRoiIdx, rect, "reference")}
      onPlace={(rect) => editor.updateRoiRect(editor.activeRoiIdx, rect)}
      onAnchorChange={(anchor) => editor.setRoiAnchor(editor.activeRoiIdx, anchor)}
      onUiScaleChange={(uiScale) => editor.setRoiUiScale(editor.activeRoiIdx, uiScale)}
      onUndo={() => editor.undo()}
    />
  {:else if id === "color"}
    <SignalDetectionControls
      {roi}
      signalPixelCounts={editor.visualPreview?.signal_pixel_counts ?? null}
      diagnostics={editor.visualPreview?.signal_diagnostics ?? null}
      roiArea={activeRoiArea}
      roiSize={activeRoiSize}
      samplingSignalIdx={samplingIdxFor("signal")}
      samplingExcludeIdx={samplingIdxFor("signal_exclude")}
      recentSample={recentSampleForActiveRoi}
      onMatchPreview={setMatchPreview}
      canSample={editor.activeFrame !== null}
      {showMask}
      onShowMask={(show) => onShowMask?.(show)}
      onToggleSignalDetection={() => editor.toggleSignalDetection(editor.activeRoiIdx)}
      onSignalConfigChange={(updater) => editor.updateSignalConfig(editor.activeRoiIdx, updater)}
      onAddSignal={() => editor.addSignal(editor.activeRoiIdx)}
      onRemoveSignal={(sIdx) => editor.removeSignal(editor.activeRoiIdx, sIdx)}
      onSetFloorFromFrame={(variant) => void editor.setMaskFloorFromFrame(variant)}
      onAddExclude={() => editor.addExcludedColor(editor.activeRoiIdx)}
      onRemoveExclude={(eIdx) => editor.removeExcludedColor(editor.activeRoiIdx, eIdx)}
      onStartSampling={(idx, list) => editor.beginSignalSampling(editor.activeRoiIdx, idx, list)}
      onAppendColor={(list) => editor.beginColorAppend(editor.activeRoiIdx, list)}
      onCancelSampling={() => editor.cancelSignalSampling()}
    />
  {:else if id === "image"}
    {#key editor.activeRoiIdx}
      <PipelineBuilder
        pipeline={editor.activeRoi?.pipeline ?? []}
        previewUpToIndex={editor.previewUpToIndex}
        onAdd={(kind) => editImage(() => editor.addStep(editor.activeRoiIdx, kind))}
        onApplyTemplate={(steps) =>
          editImage(() => editor.applyTemplate(editor.activeRoiIdx, steps))}
        onToggleEnabled={(i) => editImage(() => editor.toggleStepEnabled(editor.activeRoiIdx, i))}
        onUpdateStep={(i, step) => editImage(() => editor.updateStep(editor.activeRoiIdx, i, step))}
        onDelete={(i) => editor.removeStep(editor.activeRoiIdx, i)}
        onDuplicate={(i) => editor.duplicateStep(editor.activeRoiIdx, i)}
        onMove={(from, to) => editor.moveStep(editor.activeRoiIdx, from, to)}
        onPreviewUpTo={(i) => editImage(() => editor.setPreviewUpTo(i))}
        onClear={() => editor.clearPipeline(editor.activeRoiIdx)}
      />
    {/key}
  {:else if id === "filters"}
    <LineAppearanceControls
      {roi}
      roiSize={activeRoiSize}
      samplingInkIdx={samplingIdxFor("appearance_ink")}
      samplingBackgroundIdx={samplingIdxFor("appearance_background")}
      recentSample={recentSampleForActiveRoi}
      onMatchPreview={setMatchPreview}
      canSample={editor.activeFrame !== null}
      onToggle={() => editor.toggleLineAppearance(editor.activeRoiIdx)}
      onToggleCondition={(condition, on) =>
        editor.toggleAppearanceCondition(editor.activeRoiIdx, condition, on)}
      onUpdate={(u) => editor.updateLineAppearance(editor.activeRoiIdx, u)}
      onAddColor={(list) => editor.addAppearanceColor(editor.activeRoiIdx, list)}
      onRemoveColor={(list, i) => editor.removeAppearanceColor(editor.activeRoiIdx, list, i)}
      onStartSampling={(list, i) =>
        editor.beginSignalSampling(editor.activeRoiIdx, i, `appearance_${list}`)}
      onCancelSampling={() => editor.cancelSignalSampling()}
    />
    <div class="grid gap-4">
      <CenterLineControls
        {roi}
        onToggleCenterLineFilter={() => editor.toggleCenterLineFilter(editor.activeRoiIdx)}
        onAddBand={() => editor.addCenterLineBand(editor.activeRoiIdx)}
        onRemoveBand={(bIdx) => editor.removeCenterLineBand(editor.activeRoiIdx, bIdx)}
        onUpdateBand={(bIdx, patch) =>
          editor.updateCenterLineBand(editor.activeRoiIdx, bIdx, patch)}
      />
    </div>
    {#if roi.line_appearance?.height}
      <PxReferenceNote size={activeRoiSize} />
    {/if}
  {:else if id === "dialogue"}
    <SpeakerLabelControls
      {roi}
      samplingKeepIdx={samplingIdxFor("speaker_keep")}
      samplingDropIdx={samplingIdxFor("speaker_drop")}
      recentSample={recentSampleForActiveRoi}
      onMatchPreview={setMatchPreview}
      canSample={editor.activeFrame !== null}
      onTogglePattern={(p, on) => editor.toggleSpeakerPattern(editor.activeRoiIdx, p, on)}
      onAddCustomPattern={() => editor.addSpeakerCustomPattern(editor.activeRoiIdx)}
      onUpdateCustomPattern={(i, v) => editor.updateSpeakerCustomPattern(editor.activeRoiIdx, i, v)}
      onRemoveCustomPattern={(i) => editor.removeSpeakerCustomPattern(editor.activeRoiIdx, i)}
      onToggleLineColor={() => editor.toggleSpeakerLineColor(editor.activeRoiIdx)}
      onUpdateLineColor={(u) => editor.updateSpeakerLineColor(editor.activeRoiIdx, u)}
      onAddColor={(list) => editor.addSpeakerColor(editor.activeRoiIdx, list)}
      onRemoveColor={(list, i) => editor.removeSpeakerColor(editor.activeRoiIdx, list, i)}
      onStartSampling={(list, i) =>
        editor.beginSignalSampling(
          editor.activeRoiIdx,
          i,
          list === "keep" ? "speaker_keep" : "speaker_drop",
        )}
      onCancelSampling={() => editor.cancelSignalSampling()}
    />
    <div class="grid gap-4">
      <MultiLineControls
        {roi}
        captureIntervalMs={editor.ocrSettings.capture_interval}
        onToggleMultiLine={() => editor.toggleMultiLine(editor.activeRoiIdx)}
        onUpdateMultiLine={(patch) => editor.updateMultiLine(editor.activeRoiIdx, patch)}
      />
    </div>
  {/if}
{/snippet}

{#if single && editor.activeRoiPreset}
  {@const roi = editor.activeRoiPreset}
  {@const entry = EDITOR_SECTIONS.find((s) => s.id === (section ?? "area")) ?? EDITOR_SECTIONS[0]}
  <!-- One page: the section the pages bar points at. -->
  <section
    class="flex h-full min-h-0 flex-col"
    aria-label={entry.label}
    data-section-column={entry.id}
  >
    <!-- Same pane head as "Odczyt" above: name left, action right. -->
    <header class="border-border grid shrink-0 gap-0.5 border-b px-3 pt-1.5 pb-2.5">
      <div class="flex min-h-7 items-center justify-between gap-3">
        <h2 class="text-xs font-semibold">{entry.label}</h2>
        <SectionGuide tips={entry.tips} />
      </div>
      <p class="text-foreground-muted text-xs">{entry.hint}</p>
    </header>
    <div
      class="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto px-3 pt-3 pb-6 text-[0.8125rem] [&>*]:border-border [&>*]:bg-surface/30 [&>*]:rounded-md [&>*]:border [&>*]:p-3 [&_.text-base]:text-sm [&_.text-sm]:text-[0.8125rem] [&_.text-sm]:leading-snug [&_p]:leading-snug"
      data-section-body
    >
      {#if entry.id === "area"}
        <EditorRoiList {editor} manage />
      {/if}
      {@render controls(entry.id, roi)}
    </div>
  </section>
{:else if editor.activeRoiPreset}
  <!-- Every section is a column of its own, always open: nothing to unfold. -->
  {@const roi = editor.activeRoiPreset}
  <div
    class="@container/settings grid h-full min-h-0 min-w-0 auto-cols-[minmax(16rem,1fr)] grid-flow-col overflow-x-auto @min-[78rem]/settings:auto-cols-[minmax(0,1fr)] @min-[78rem]/settings:overflow-x-hidden"
  >
    {#each EDITOR_SECTIONS as entry (entry.id)}
      <InspectorSection
        section={entry}
        summary={sectionSummary(editor, entry.id)}
        focused={section === entry.id}
        onFocus={() => onSection?.(section === entry.id ? null : entry.id)}
      >
        {#if entry.id === "area"}
          <EditorRoiList {editor} manage />
        {/if}
        {@render controls(entry.id, roi)}
      </InspectorSection>
    {/each}
  </div>
{:else}
  <div class="grid gap-3 p-4 text-sm">
    <EditorRoiList {editor} manage />
    <p class="font-medium">Brak obszaru napisów</p>
    <p class="text-foreground-muted">Dodaj obszar, aby wskazać, gdzie gra pokazuje napisy.</p>
  </div>
{/if}
