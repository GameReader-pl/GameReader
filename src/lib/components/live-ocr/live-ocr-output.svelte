<script lang="ts">
  import LiveOcrErrorBanner from "./live-ocr-error-banner.svelte";
  import LiveOcrEmptyState from "./live-ocr-empty-state.svelte";
  import LiveOcrRecognizedLines from "./live-ocr-recognized-lines.svelte";
  import LiveOcrTimingsPanel from "./live-ocr-timings-panel.svelte";
  import LiveOcrStageImages from "./live-ocr-stage-images.svelte";
  import LiveOcrDetectionCrops from "./live-ocr-detection-crops.svelte";
  import LiveOcrFrameDiagnostics from "./live-ocr-frame-diagnostics.svelte";
  import LiveOcrHistoryPanel from "./live-ocr-history-panel.svelte";
  import type { OcrHistory } from "./live-ocr-history.svelte";
  import type { PreviewLine, PreviewResult, SubtitleDetectionConfig } from "#lib/bindings.ts";

  interface Props {
    result: PreviewResult | null;
    error: string | null;
    recognized: PreviewLine[];
    stale: boolean;
    confidenceThreshold: number;
    /** Whether a preset with a selected ROI is ready to run. */
    ready: boolean;
    /** Decision history; omitted, the panel is not shown. */
    history?: OcrHistory;
    /** The selected ROI's signal mask, for the mask's wording. */
    signalConfig?: SubtitleDetectionConfig | null;
  }

  let {
    result,
    error,
    recognized,
    stale,
    confidenceThreshold,
    ready,
    history,
    signalConfig = null,
  }: Props = $props();
</script>

<div class="@container flex min-h-full flex-col gap-6 p-6">
  {#if error}
    <LiveOcrErrorBanner message={error} />
  {/if}

  {#if !result}
    <LiveOcrEmptyState {ready} />
  {:else}
    <LiveOcrStageImages
      capturedPng={result.captured_png}
      preprocessedPng={result.preprocessed_png}
    />
    {#if result.diagnostics}
      <LiveOcrFrameDiagnostics
        diagnostics={result.diagnostics}
        signal={result.signal_diagnostics ?? null}
        perSignal={result.signal_pixel_counts ?? []}
        {signalConfig}
      />
    {/if}
    <div class="grid grid-cols-1 gap-6 @min-[56rem]:grid-cols-[minmax(0,1fr)_22rem]">
      <LiveOcrRecognizedLines
        {recognized}
        emitted={result.recognized ?? []}
        {stale}
        {confidenceThreshold}
        rejectedText={result.rejected_text}
        rejectedConfidence={result.rejected_confidence ?? null}
        rejectedReason={result.rejected_reason ?? null}
      />
      <LiveOcrTimingsPanel
        timings={result.timings}
        captureMs={result.capture_ms}
        totalMs={result.total_ms}
      />
    </div>
    <LiveOcrDetectionCrops crops={result.det_crop_pngs ?? []} />
  {/if}

  {#if history}
    <LiveOcrHistoryPanel {history} {signalConfig} />
  {/if}
</div>
