<script lang="ts">
  import type {
    FrameDiagnostics,
    SignalDiagnostics,
    SubtitleDetectionConfig,
  } from "#lib/bindings.ts";
  import { countWithShare } from "#lib/components/preset-editor/signal-verdict.ts";
  import { explainFrame, TONE_CLASS } from "./live-ocr-diagnostics";
  import LiveOcrLineVerdicts from "./live-ocr-line-verdicts.svelte";

  interface Props {
    diagnostics: FrameDiagnostics;
    signal: SignalDiagnostics | null;
    perSignal: number[];
    signalConfig: SubtitleDetectionConfig | null;
  }

  let { diagnostics, signal, perSignal, signalConfig }: Props = $props();

  const why = $derived(
    explainFrame(diagnostics.verdict, {
      signal,
      perSignal,
      signalConfig,
      replayed: diagnostics.recognition_replayed,
    }),
  );
</script>

<section class="grid content-start gap-3" aria-labelledby="lo-why-title">
  <h2 id="lo-why-title" class="text-sm font-semibold">Dlaczego</h2>
  <div class="border-border bg-card rounded-md border">
    <div class="border-border grid gap-1 border-b px-4 py-3" role="status">
      <p class="text-sm font-medium {TONE_CLASS[why.tone]}" data-testid="frame-verdict">
        {why.label}
      </p>
      <p class="text-foreground-muted text-xs">{why.detail}</p>
      {#if why.fix}
        <p class="text-foreground-muted text-xs">
          Popraw: <code class="font-mono">{why.fix}</code>
        </p>
      {/if}
      {#if signal}
        <p class="text-foreground-muted text-xs tabular-nums">
          Maska sygnału: {countWithShare(signal.union, signal.total)} w kolorach napisów, minimum {countWithShare(
            signal.floor,
            signal.total,
          )}{#if signal.excluded > 0}, wykluczono {countWithShare(
              signal.excluded,
              signal.total,
            )}{/if}
        </p>
      {/if}
    </div>
    <LiveOcrLineVerdicts lines={diagnostics.lines} />
  </div>
</section>
