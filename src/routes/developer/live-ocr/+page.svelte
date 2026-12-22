<script lang="ts">
  import { onDestroy } from "svelte";
  import { LiveOcrState } from "#lib/components/live-ocr/live-ocr-state.svelte.ts";
  import LiveOcrSessionWarning from "#lib/components/live-ocr/live-ocr-session-warning.svelte";
  import LiveOcrActionBar from "#lib/components/live-ocr/live-ocr-action-bar.svelte";
  import LiveOcrPresetSelector from "#lib/components/live-ocr/live-ocr-preset-selector.svelte";
  import LiveOcrSourcePicker from "#lib/components/live-ocr/live-ocr-source-picker.svelte";
  import LiveOcrParamControls from "#lib/components/live-ocr/live-ocr-param-controls.svelte";
  import LiveOcrOutput from "#lib/components/live-ocr/live-ocr-output.svelte";

  const ocrState = new LiveOcrState();

  $effect(() => {
    void ocrState.refreshSessionState();
  });

  onDestroy(() => {
    ocrState.dispose();
  });
</script>

<svelte:head>
  <title>Podgląd OCR · GameReader</title>
</svelte:head>

<!-- Workbench: the result fills the left and scrolls; the right panel holds every
     input, so the thresholds stay in reach while the loop runs. -->
<div class="bg-background text-foreground @container flex h-full w-full flex-col overflow-hidden">
  <h1 class="sr-only">Podgląd OCR</h1>
  <div
    class="grid min-h-0 flex-1 grid-cols-1 overflow-y-auto @min-[44rem]:grid-cols-[minmax(0,1fr)_clamp(19rem,28%,24rem)] @min-[44rem]:grid-rows-[minmax(0,1fr)] @min-[44rem]:overflow-hidden"
  >
    <section class="min-w-0 @min-[44rem]:overflow-y-auto" aria-label="Wynik podglądu">
      <LiveOcrOutput
        result={ocrState.lastResult}
        error={ocrState.lastError}
        recognized={ocrState.lastRecognized}
        stale={ocrState.lastRecognizedStale}
        confidenceThreshold={ocrState.confidenceThreshold}
        ready={!!ocrState.preset && !!ocrState.roiName}
        history={ocrState.history}
        signalConfig={ocrState.currentRoi?.signal_detection ?? null}
      />
    </section>

    <aside
      class="border-border bg-card order-first min-w-0 border-b @min-[44rem]:order-none @min-[44rem]:overflow-y-auto @min-[44rem]:border-b-0 @min-[44rem]:border-l"
      aria-label="Ustawienia podglądu"
    >
      {#if ocrState.sessionActive}
        <div class="border-border border-b p-4">
          <LiveOcrSessionWarning show />
        </div>
      {/if}

      <div class="border-border border-b p-4">
        <LiveOcrActionBar state={ocrState} />
      </div>

      <section class="border-border grid gap-3 border-b p-4" aria-labelledby="lo-preset-title">
        <h2 id="lo-preset-title" class="text-sm font-semibold">Preset</h2>
        <LiveOcrPresetSelector
          presetName={ocrState.presetName}
          onLoadPreset={() => void ocrState.loadPresetFromFile()}
          rois={ocrState.roiOptions}
          roiName={ocrState.roiName}
          onRoiChange={(name) => (ocrState.roiName = name)}
        />
      </section>

      <section class="border-border grid gap-3 border-b p-4" aria-labelledby="lo-source-title">
        <h2 id="lo-source-title" class="text-sm font-semibold">Źródło</h2>
        <LiveOcrSourcePicker onTargetChange={(target) => (ocrState.captureTarget = target)} />
      </section>

      <section class="grid gap-4 p-4" aria-labelledby="lo-params-title">
        <header class="grid gap-0.5">
          <h2 id="lo-params-title" class="text-sm font-semibold">Progi</h2>
          <p class="text-foreground-muted text-xs">Działają od następnej klatki.</p>
        </header>
        <LiveOcrParamControls state={ocrState} />
      </section>
    </aside>
  </div>
</div>
