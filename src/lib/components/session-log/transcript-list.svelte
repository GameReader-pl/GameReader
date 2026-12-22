<script lang="ts">
  import Info from "@lucide/svelte/icons/info";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import { Button } from "$lib/components/ui/button/index.js";
  import { cn } from "$lib/utils.js";
  import { timeOnly } from "./log-format";
  import { readingDiffers, type TranscriptEntry } from "./transcript";

  let { entries }: { entries: TranscriptEntry[] } = $props();
  const instanceId = $props.id();
  const decimal = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 2 });
  let openDetails = $state<string | null>(null);
</script>

<ol
  class="@container divide-border grid grid-cols-[max-content_minmax(0,1fr)_max-content] gap-x-3 divide-y"
  aria-label="Wykryte napisy"
>
  {#each entries as entry, index (entry.key)}
    {@const confidence =
      entry.confidence !== null && entry.confidence < 0.995
        ? Math.round(entry.confidence * 100)
        : null}
    {@const latest = index === entries.length - 1}
    {@const hasDetails = entry.playback || confidence !== null || entry.roi}
    {@const detailsId = `${instanceId}-reading-${index}`}
    <li
      class={cn(
        "col-span-full grid min-h-11 grid-cols-[minmax(0,1fr)_auto] items-start gap-x-3 gap-y-1 px-3 py-2 @2xl:grid-cols-subgrid",
        latest && "bg-surface/50",
      )}
    >
      <time
        datetime={entry.ts}
        class="text-foreground-muted max-w-32 truncate py-1.5 font-mono text-xs tabular-nums"
      >
        {timeOnly(entry.ts)}
      </time>
      <div class="col-span-full min-w-0 @2xl:col-span-1 @2xl:pt-1">
        <p class="text-foreground text-sm leading-snug wrap-anywhere">
          {entry.played ?? entry.detected}
        </p>
        {#if readingDiffers(entry)}
          <p class="text-foreground-muted mt-0.5 text-xs leading-snug wrap-anywhere">
            Odczytano: {entry.detected}
          </p>
        {/if}
      </div>
      <div
        class="col-start-2 row-start-1 grid min-h-7 grid-cols-[auto_1.75rem] items-center gap-1 @2xl:col-start-3"
      >
        <span
          class="inline-flex items-center justify-end gap-1.5 text-xs font-medium whitespace-nowrap"
          class:text-success={entry.played !== null}
          class:text-foreground-muted={entry.played === null}
        >
          {#if entry.played !== null}
            <Volume2 class="size-3.5" aria-hidden="true" />
            Odtworzono
          {:else}
            Bez nowego klipu
          {/if}
        </span>
        {#if hasDetails}
          <Button
            variant="ghost"
            size="icon-sm"
            class="text-foreground-muted"
            aria-label={entry.playback ? "Szczegóły odtwarzania" : "Szczegóły odczytu"}
            aria-expanded={openDetails === entry.key}
            aria-controls={openDetails === entry.key ? detailsId : undefined}
            onclick={() => (openDetails = openDetails === entry.key ? null : entry.key)}
          >
            <Info class="size-3.5" aria-hidden="true" />
          </Button>
        {/if}
      </div>
      {#if hasDetails && openDetails === entry.key}
        <dl
          id={detailsId}
          class="text-foreground-muted col-span-full flex flex-wrap gap-x-5 gap-y-1 pb-1 text-xs @2xl:col-start-2"
        >
          {#if entry.playback}
            <div class="flex flex-wrap items-baseline gap-1.5">
              <dt>Od klatki do kolejki audio (E2E)</dt>
              <dd class="text-foreground tabular-nums">
                {entry.playback.e2eMs === null
                  ? "Brak pomiaru"
                  : `${decimal.format(entry.playback.e2eMs)} ms`}
              </dd>
            </div>
            {#if entry.playback.speed !== null}
              <div class="flex items-baseline gap-1.5">
                <dt>Tempo</dt>
                <dd class="text-foreground tabular-nums">
                  {decimal.format(entry.playback.speed)}×
                </dd>
              </div>
            {/if}
          {/if}
          {#if confidence !== null}
            <div class="flex items-baseline gap-1.5">
              <dt>OCR</dt>
              <dd class="text-foreground tabular-nums">{confidence}% pewności</dd>
            </div>
          {/if}
          {#if entry.roi}
            <div class="flex flex-wrap items-baseline gap-1.5">
              <dt>Obszar</dt>
              <dd class="text-foreground font-mono wrap-anywhere">{entry.roi}</dd>
            </div>
          {/if}
        </dl>
      {/if}
    </li>
  {/each}
</ol>
