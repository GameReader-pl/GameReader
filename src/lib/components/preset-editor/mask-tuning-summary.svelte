<script lang="ts">
  import WandSparkles from "@lucide/svelte/icons/wand-sparkles";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { formatShare } from "./signal-detection-model";
  import { floorPixels } from "./signal-mask";
  import type { LabelScore, TuningSuggestion } from "./mask-tuning";
  import type { SubtitleDetectionConfig } from "#lib/bindings.ts";

  type Props = {
    score: LabelScore;
    suggestion: TuningSuggestion | null;
    config: SubtitleDetectionConfig;
    /** The ROI's pixels on the reference frame, to show the floor in px. */
    roiArea: number | null;
    onApply: (suggestion: TuningSuggestion) => void;
  };

  let { score, suggestion, config, roiArea, onApply }: Props = $props();

  const floorPx = $derived(
    suggestion?.floorRatio != null && roiArea !== null
      ? floorPixels({ ...config, min_ratio: suggestion.floorRatio }, roiArea)
      : null,
  );
  const perfect = $derived(score.misses === 0 && score.falseAlarms === 0);
</script>

<div class="grid gap-1.5 text-sm" data-testid="mask-tuning-summary">
  <h2 class="text-sm font-semibold">Maska kolorów na tych zrzutach</h2>
  <p class="text-foreground-muted tabular-nums">
    Ocenione zrzuty: {score.labelled} · dobrze przepuszczone: {score.hits} · przepuszczone bez napisu:
    <span class={score.falseAlarms > 0 ? "text-warning" : ""}>{score.falseAlarms}</span>
    · pominięte napisy:
    <span class={score.misses > 0 ? "text-destructive" : ""}>{score.misses}</span>
  </p>
  {#if perfect && score.labelled > 0 && score.labelled === score.hits}
    <p class="text-foreground-muted">
      Maska przepuszcza wszystkie napisy. Dodaj zrzut bez napisu, aby sprawdzić, czy pomija tło.
    </p>
  {:else if perfect && score.labelled > 0}
    <p class="text-success">Maska działa dobrze na wszystkich ocenionych zrzutach.</p>
  {:else if suggestion === null}
    <p class="text-foreground-muted">
      Oznacz co najmniej jeden zrzut z napisem i jeden bez, aby dostać podpowiedź minimum.
    </p>
  {:else if suggestion.variants}
    {@const variants = suggestion.variants}
    <div class="flex flex-wrap items-start gap-2" data-testid="mask-tuning-variants">
      <div class="flex flex-1 flex-col gap-0.5">
        <p>Podpowiedź minimum dla warunków:</p>
        {#each variants.termFloors as floors, v (v)}
          <p class="tabular-nums">
            Wariant {v + 1}:
            {#each floors as floor, t (t)}{t > 0 ? " · " : ""}warunek {t + 1}:
              {floor === null ? "bez zmian" : `${formatShare(floor)} obszaru`}{/each}
          </p>
        {/each}
        {#if variants.uncovered > 0}
          <p class="text-warning">
            Zrzuty z napisem, których nie obejmuje żaden wariant: {variants.uncovered} — dodaj wariant
            lub popraw kolory.
          </p>
        {/if}
      </div>
      {#if variants.termFloors.some((floors) => floors.some((f) => f !== null))}
        <Button variant="outline" size="sm" onclick={() => onApply(suggestion)}>
          <WandSparkles />
          Ustaw
        </Button>
      {/if}
    </div>
  {:else if suggestion.floorRatio === null}
    <p class="text-foreground-muted">
      Na jednym ze zrzutów z napisem maska nie znajduje żadnego piksela — popraw kolory lub
      podobieństwo.
    </p>
  {:else}
    <div class="flex flex-wrap items-center gap-2">
      <p class="flex-1">
        Podpowiedź: minimum {formatShare(suggestion.floorRatio)} obszaru{#if floorPx !== null}
          ({floorPx} px na zrzucie odniesienia){/if}{#each suggestion.ceilings as c (c.signal)},
          maksimum koloru {c.signal + 1}: {formatShare(c.ratio)}{/each}.
      </p>
      <Button variant="outline" size="sm" onclick={() => onApply(suggestion)}>
        <WandSparkles />
        Ustaw
      </Button>
    </div>
  {/if}
</div>
