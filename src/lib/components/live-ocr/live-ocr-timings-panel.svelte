<script lang="ts">
  import { fmtMs } from "#lib/utils/format.ts";
  import type { PreviewTimings } from "#lib/bindings.ts";

  interface Props {
    timings: PreviewTimings;
    captureMs: number | null;
    totalMs: number | null;
  }

  let { timings, captureMs, totalMs }: Props = $props();

  const stages = $derived([
    { label: "Przechwycenie", ms: captureMs ?? 0 },
    { label: "Preprocessing", ms: timings.preprocess_ms ?? 0 },
    { label: "pHash", ms: timings.phash_ms ?? 0 },
    { label: "Detekcja", ms: timings.ocr_det_ms ?? 0 },
    { label: "Rozpoznawanie", ms: timings.ocr_rec_ms ?? 0 },
    { label: "FSM", ms: timings.fsm_ms ?? 0 },
    { label: "Emisja", ms: timings.emission_ms ?? 0 },
  ]);

  // Bars share one scale: the frame total, or the stage sum if that is larger.
  const scale = $derived(
    Math.max(
      totalMs ?? 0,
      stages.reduce((sum, s) => sum + s.ms, 0),
      0.001,
    ),
  );
  const slowest = $derived(Math.max(...stages.map((s) => s.ms)));
</script>

<section class="grid content-start gap-3" aria-labelledby="lo-time-title">
  <h2 id="lo-time-title" class="text-sm font-semibold">Czasy etapów</h2>
  <dl class="border-border bg-card grid rounded-md border px-4 py-2 text-sm">
    {#each stages as stage (stage.label)}
      <div class="grid grid-cols-[7.5rem_minmax(0,1fr)_5.5rem] items-center gap-3 py-1">
        <dt class="text-foreground-muted">{stage.label}</dt>
        <div class="bg-surface h-1 overflow-hidden rounded-sm" aria-hidden="true">
          <div
            class="h-full rounded-sm {stage.ms > 0 && stage.ms === slowest
              ? 'bg-foreground'
              : 'bg-foreground-muted/60'}"
            style:width="{Math.min(100, (stage.ms / scale) * 100)}%"
          ></div>
        </div>
        <dd class="text-right font-mono tabular-nums">{fmtMs(stage.ms)}</dd>
      </div>
    {/each}
    <div
      class="border-border mt-1 grid grid-cols-[7.5rem_minmax(0,1fr)_5.5rem] items-center gap-3 border-t pt-2 pb-1"
    >
      <dt class="font-semibold">Razem</dt>
      <span></span>
      <dd class="text-right font-mono font-semibold tabular-nums">{fmtMs(totalMs)}</dd>
    </div>
  </dl>
</section>
