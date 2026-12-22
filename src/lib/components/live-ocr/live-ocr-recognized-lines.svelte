<script lang="ts">
  import type { PreviewLine, RejectReason } from "#lib/bindings.ts";

  interface Props {
    /** Every line the recognizer read (pre-gate), carried over when stale. */
    recognized: PreviewLine[];
    /** Lines the emission gate actually emitted this frame. */
    emitted: PreviewLine[];
    stale: boolean;
    rejectedText: string | null;
    rejectedConfidence: number | null;
    rejectedReason: RejectReason | null;
    confidenceThreshold: number;
  }

  let {
    recognized,
    emitted,
    stale,
    rejectedText,
    rejectedConfidence,
    rejectedReason,
    confidenceThreshold,
  }: Props = $props();

  const REJECT_LABELS: Record<RejectReason, string> = {
    center_line: "poza pasem filtra położenia",
    too_short: "za krótkie",
    low_confidence: "niepewny odczyt",
    speaker_color: "kolor imienia mówcy",
    line_appearance: "wygląd linii",
  };

  const emittedText = $derived(emitted.map((l) => l.text).join(" / "));
</script>

<section class="grid content-start gap-3" aria-labelledby="lo-read-title">
  <header class="flex items-center justify-between gap-3">
    <h2 id="lo-read-title" class="text-sm font-semibold">Odczyt</h2>
    {#if stale && recognized.length > 0}
      <span
        class="border-border text-foreground-muted rounded-sm border px-1.5 py-0.5 text-xs"
        title="Bieżąca klatka została pominięta (pHash / dedup); pokazano ostatnią rozpoznaną klatkę."
      >
        z poprzedniej klatki
      </span>
    {/if}
  </header>

  <div class="border-border bg-card rounded-md border">
    {#if recognized.length === 0}
      <p class="text-foreground-muted px-4 py-3 text-sm">Jeszcze nic nie rozpoznano.</p>
    {:else}
      <ul class="divide-border divide-y {stale ? 'opacity-60' : ''}">
        {#each recognized as line, i (i)}
          {@const confidence = line.confidence ?? 0}
          {@const low = confidence < confidenceThreshold}
          <li class="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-4 px-4 py-2.5">
            <p class="text-base break-words">{line.text}</p>
            <p class="flex items-baseline gap-2 text-right">
              {#if low}
                <span class="text-warning text-xs">poniżej progu</span>
              {/if}
              <span
                class="font-mono text-sm tabular-nums {low ? 'text-warning' : 'text-foreground'}"
                title={line.bbox
                  ? `bbox: ${line.bbox.map((v) => v?.toFixed(1) ?? "—").join(", ")}`
                  : undefined}>{confidence.toFixed(3)}</span
              >
            </p>
          </li>
        {/each}
      </ul>
    {/if}

    <dl class="border-border grid gap-1.5 border-t px-4 py-3 text-sm">
      <div class="grid grid-cols-[7rem_minmax(0,1fr)] gap-3">
        <dt class="text-foreground-muted">Wyemitowano</dt>
        <dd class="break-words">
          {#if emittedText}
            {emittedText}
          {:else}
            <span class="text-foreground-muted">nic w tej klatce</span>
          {/if}
        </dd>
      </div>
      {#if rejectedText}
        <div class="grid grid-cols-[7rem_minmax(0,1fr)] gap-3">
          <dt class="text-destructive">Odrzucono</dt>
          <dd class="break-words">
            <span class="font-mono">{rejectedText}</span>
            <span class="text-foreground-muted">
              {#if rejectedReason}· {REJECT_LABELS[rejectedReason]}{/if}
              {#if rejectedConfidence !== null}
                · pewność <span class="font-mono tabular-nums">{rejectedConfidence.toFixed(3)}</span
                >
              {/if}
            </span>
          </dd>
        </div>
      {/if}
    </dl>
  </div>
</section>
