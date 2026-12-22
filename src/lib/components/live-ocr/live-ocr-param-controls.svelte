<script lang="ts">
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { round2 } from "#lib/utils/format.ts";
  import type { LiveOcrState } from "./live-ocr-state.svelte";

  interface Props {
    state: LiveOcrState;
  }

  let { state }: Props = $props();
</script>

{#snippet param(
  id: string,
  label: string,
  hint: string,
  value: number,
  display: string,
  unit: string,
  min: number,
  max: number,
  step: number,
  onChange: (v: number) => void,
)}
  <div class="grid gap-1.5">
    <div class="flex items-baseline justify-between gap-3">
      <span id="{id}-label" class="text-sm">{label}</span>
      <span class="font-mono text-sm tabular-nums"
        >{display}{#if unit}<span class="text-foreground-muted ml-0.5 text-xs">{unit}</span
          >{/if}</span
      >
    </div>
    <Slider
      {id}
      type="single"
      {value}
      {min}
      {max}
      {step}
      aria-labelledby="{id}-label"
      aria-describedby="{id}-hint"
      onValueChange={(v) => onChange(v as number)}
    />
    <p id="{id}-hint" class="text-foreground-muted text-xs text-pretty">{hint}</p>
  </div>
{/snippet}

<div class="grid gap-5">
  {@render param(
    "lp-interval",
    "Interwał",
    "Przerwa między klatkami w pętli.",
    state.captureInterval,
    String(state.captureInterval),
    "ms",
    100,
    1000,
    10,
    (v) => (state.captureInterval = v),
  )}
  {@render param(
    "lp-conf",
    "Próg pewności",
    "Linie z niższą pewnością są odrzucane.",
    state.confidenceThreshold,
    round2(state.confidenceThreshold).toFixed(2),
    "",
    0,
    1,
    0.01,
    (v) => (state.confidenceThreshold = round2(v)),
  )}
  {@render param(
    "lp-min-len",
    "Min. długość tekstu",
    "Krótsze odczyty są odrzucane.",
    state.minTextLength,
    String(state.minTextLength),
    "zn.",
    1,
    64,
    1,
    (v) => (state.minTextLength = v),
  )}
  {@render param(
    "lp-em-sim",
    "Podobieństwo emisji",
    "Odczyt tak podobny do poprzedniego nie jest emitowany ponownie.",
    state.emissionSimilarity,
    round2(state.emissionSimilarity).toFixed(2),
    "",
    0,
    1,
    0.01,
    (v) => (state.emissionSimilarity = round2(v)),
  )}
</div>
