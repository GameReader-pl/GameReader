<script lang="ts">
  import { CircleAlert, CircleCheck, Plus, Trash2, X } from "@lucide/svelte";
  import { Button } from "#lib/components/ui/button/index.ts";
  import * as Select from "#lib/components/ui/select/index.ts";
  import { variantFloorsFromFrame } from "./mask-tuning";
  import { formatShare } from "./signal-detection-model";
  import PxRangeField from "./px-range-field.svelte";
  import {
    ceilingPxFromShare,
    ceilingShareFromPx,
    floorPxFromShare,
    floorShareFromPx,
  } from "./pixel-share";
  import { termHolds } from "./signal-mask";
  import { termSignalsLabel } from "./signal-verdict";
  import { formatRgb, rgbCss } from "./signal-color";
  import {
    DEFAULT_TERM_MIN_RATIO,
    MAX_MASK_TERMS,
    MAX_MASK_VARIANTS,
    copyVariants,
    withVariantLegacyFloor,
  } from "./mask-variants";
  import type {
    MaskTerm,
    MaskVariant,
    SignalDiagnostics,
    SubtitleDetectionConfig,
    TermDiagnostics,
  } from "#lib/bindings.ts";

  type Props = {
    cfg: SubtitleDetectionConfig;
    /** The ROI's area on the active screenshot; minimums are typed in its pixels. */
    areaPx?: number | null;
    diagnostics: SignalDiagnostics | null;
    onChange: (updater: (cfg: SubtitleDetectionConfig) => SubtitleDetectionConfig) => void;
    /** Sets one variant's minimums from the active screenshot. */
    onSetFromFrame: (variant: number) => void;
  };

  let { cfg, areaPx = null, diagnostics, onChange, onSetFromFrame }: Props = $props();

  const variants = $derived(cfg.variants ?? []);
  const signals = $derived(cfg.signals ?? []);

  /** Colours the variant does not use yet; one colour needs one condition. */
  function freeSignals(variant: MaskVariant): number[] {
    const used = variant.terms.flatMap((t) => t.signals);
    return signals.map((_, i) => i).filter((i) => !used.includes(i));
  }

  /** Writes new variants and keeps the fields older apps read permissive. */
  function setVariants(update: (variants: MaskVariant[]) => MaskVariant[]) {
    onChange((c) =>
      withVariantLegacyFloor({ ...c, variants: update(copyVariants(c.variants ?? [])) }),
    );
  }

  function updateTerm(v: number, t: number, update: (term: MaskTerm) => MaskTerm) {
    setVariants((list) => {
      list[v].terms[t] = update(list[v].terms[t]);
      return list;
    });
  }

  function toggleSignal(v: number, t: number, signal: number) {
    updateTerm(v, t, (term) => {
      const on = term.signals.includes(signal);
      // A term must keep one signal; the last one cannot be switched off here.
      if (on && term.signals.length === 1) return term;
      const next = on ? term.signals.filter((s) => s !== signal) : [...term.signals, signal];
      return { ...term, signals: next.sort((a, b) => a - b) };
    });
  }

  const fieldId = $props.id();

  /** A term's range in the unit it is typed in: area pixels, else percent. */
  function termRange(term: MaskTerm) {
    if (areaPx !== null) {
      return {
        unit: "px" as const,
        max: areaPx,
        from: floorPxFromShare(term.min_ratio ?? 0, areaPx),
        to: term.max_ratio == null ? null : ceilingPxFromShare(term.max_ratio, areaPx),
      };
    }
    return {
      unit: "%" as const,
      max: 100,
      step: 0.01,
      from: (term.min_ratio ?? 0) * 100,
      to: term.max_ratio == null ? null : term.max_ratio * 100,
    };
  }

  function setTermRange(v: number, t: number, from: number | null, to: number | null) {
    const floor = from === null ? 0 : areaPx !== null ? floorShareFromPx(from, areaPx) : from / 100;
    const ceiling =
      to === null ? null : areaPx !== null ? ceilingShareFromPx(to, areaPx) : to / 100;
    updateTerm(v, t, (term) => {
      const next: MaskTerm = { ...term, min_ratio: floor };
      if (ceiling === null) delete next.max_ratio;
      else next.max_ratio = ceiling;
      return next;
    });
  }

  /** What a term counted on the screenshot, in pixels like its thresholds. */
  function termReadout(m: TermDiagnostics, ok: boolean) {
    const count = m.count.toLocaleString("pl-PL");
    const share = formatShare(m.count / Math.max(1, diagnostics?.total ?? 1));
    if (ok) return `Na zrzucie: ${count} px (${share})`;
    if (m.count < m.floor) return `Za mało: ${count} px z ${m.floor.toLocaleString("pl-PL")}`;
    return `Za dużo: ${count} px, najwyżej ${(m.ceiling ?? 0).toLocaleString("pl-PL")}`;
  }

  function addTerm(v: number) {
    setVariants((list) => {
      const [free] = freeSignals(list[v]);
      list[v].terms.push({ signals: [free], min_ratio: DEFAULT_TERM_MIN_RATIO });
      return list;
    });
  }

  function removeTerm(v: number, t: number) {
    setVariants((list) => {
      list[v].terms.splice(t, 1);
      return list.filter((variant) => variant.terms.length > 0);
    });
  }

  // A new variant starts as a copy of the last one — styles usually share
  // the background and differ in the text colour — with its last term moved
  // to the first signal no variant uses yet, so it is not a duplicate.
  function addVariant() {
    setVariants((list) => {
      const next = copyVariants(list.slice(-1))[0] ?? { terms: [] };
      const used = new Set(list.flatMap((v) => v.terms.flatMap((t) => t.signals)));
      const free = signals.findIndex((_, i) => !used.has(i));
      const last = next.terms.at(-1);
      if (last && free >= 0) last.signals = [free];
      return [...list, next];
    });
  }

  function removeVariant(v: number) {
    setVariants((list) => list.filter((_, i) => i !== v));
  }

  function figure(v: number, t: number) {
    return diagnostics?.variants[v]?.terms[t] ?? null;
  }
</script>

{#snippet divider(word: string)}
  <div class="text-foreground-muted flex items-center gap-2 text-xs" aria-hidden="true">
    <span class="h-px flex-1 bg-border"></span>
    {word}
    <span class="h-px flex-1 bg-border"></span>
  </div>
{/snippet}

{#snippet swatch(idx: number)}
  <span
    class="border-border-strong size-3.5 rounded-sm border"
    style="background: {rgbCss(signals[idx]?.color ?? [0, 0, 0])}"
  ></span>
  {idx + 1}
{/snippet}

<div class="grid min-w-0 gap-3" data-testid="mask-variants">
  {#each variants as variant, v (v)}
    {@const measured = diagnostics?.variants[v] ?? null}
    {@const free = freeSignals(variant)}
    {#if v > 0}
      {@render divider("lub")}
    {/if}
    <section
      class="border-border grid gap-2.5 rounded-md border p-2.5"
      aria-label="Wariant {v + 1}"
    >
      <div class="flex min-h-6 items-center gap-2">
        <h5 class="text-sm font-medium">Wariant {v + 1}</h5>
        <!-- With one variant the verdict above the colours already says it. -->
        {#if measured && variants.length > 1}
          <span
            class="inline-flex items-center gap-1 text-xs {measured.holds
              ? 'text-success'
              : 'text-foreground-muted'}"
          >
            {#if measured.holds}
              <CircleCheck class="size-3.5" aria-hidden="true" />
              pasuje
            {:else}
              <CircleAlert class="size-3.5" aria-hidden="true" />
              nie pasuje
            {/if}
          </span>
        {/if}
        {#if variants.length > 1}
          <Button
            variant="ghost"
            size="icon-xs"
            class="hover:text-destructive ml-auto"
            aria-label="Usuń wariant {v + 1}"
            onclick={() => removeVariant(v)}
          >
            <Trash2 />
          </Button>
        {/if}
      </div>

      {#each variant.terms as term, t (t)}
        {@const measuredTerm = figure(v, t)}
        {@const label = `warunek ${t + 1} wariantu ${v + 1}`}
        {@const several = term.signals.length > 1}
        {#if t > 0}
          {@render divider("i")}
        {/if}
        <div class="flex items-start gap-1.5">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1.5">
            <div
              class="flex flex-wrap items-center gap-1 text-xs"
              role="group"
              aria-label="Kolory: {label}"
            >
              {#each term.signals as s, i (s)}
                {#if i > 0}<span class="text-foreground-muted">lub</span>{/if}
                {#if several}
                  <button
                    type="button"
                    class="border-border hover:bg-surface focus-visible:ring-ring inline-flex min-h-7 items-center gap-1.5 rounded border px-1.5 font-medium tabular-nums outline-none focus-visible:ring-2"
                    aria-label="Usuń kolor {s + 1} z: {label}"
                    onclick={() => toggleSignal(v, t, s)}
                  >
                    {@render swatch(s)}
                    <X class="text-foreground-muted size-3" aria-hidden="true" />
                  </button>
                {:else}
                  <span
                    class="inline-flex min-h-7 items-center gap-1.5 font-medium tabular-nums"
                    title={signals[s] ? formatRgb(signals[s].color) : undefined}
                  >
                    {@render swatch(s)}
                  </span>
                {/if}
              {/each}
              {#if free.length > 0}
                <!-- An action, not a choice: the value never sticks. -->
                <Select.Root
                  type="single"
                  bind:value={() => "", () => {}}
                  onValueChange={(s) => toggleSignal(v, t, Number(s))}
                >
                  <Select.Trigger
                    size="sm"
                    class="text-foreground-muted w-auto border-transparent bg-transparent"
                    aria-label="Dodaj kolor do: {label}"
                  >
                    lub…
                  </Select.Trigger>
                  <Select.Content>
                    {#each free as s (s)}
                      <Select.Item value={String(s)} label="Kolor {s + 1}">
                        {@render swatch(s)}
                        <span class="text-foreground-muted tabular-nums">
                          {formatRgb(signals[s].color)}
                        </span>
                      </Select.Item>
                    {/each}
                  </Select.Content>
                </Select.Root>
              {/if}
            </div>
            <PxRangeField
              id="{fieldId}-{v}-{t}"
              fromAria="Minimum: {label}{areaPx === null ? ' (% obszaru)' : ' (px)'}"
              toAria="Maksimum: {label}{areaPx === null ? ' (% obszaru)' : ' (px)'}"
              {...termRange(term)}
              toOptional
              onCommit={(from, to) => setTermRange(v, t, from, to)}
            />
            <!-- One colour's share is in the colour list; a sum is only here. -->
            {#if measuredTerm && (several || !termHolds(measuredTerm))}
              {@const ok = termHolds(measuredTerm)}
              <span
                class="inline-flex items-center gap-1 text-xs tabular-nums {ok
                  ? 'text-foreground-muted'
                  : 'text-warning'}"
                title="{termSignalsLabel(
                  term,
                )}: {measuredTerm.count} px, minimum {measuredTerm.floor} px"
              >
                {#if !ok}<CircleAlert class="size-3.5" aria-hidden="true" />{/if}
                {termReadout(measuredTerm, ok)}
              </span>
            {/if}
          </div>
          {#if variant.terms.length > 1}
            <Button
              variant="ghost"
              size="icon-xs"
              class="hover:text-destructive mt-0.5 shrink-0"
              aria-label="Usuń {label}"
              onclick={() => removeTerm(v, t)}
            >
              <X />
            </Button>
          {/if}
        </div>
      {/each}

      <div class="flex flex-wrap gap-1.5">
        <Button
          variant="outline"
          size="sm"
          aria-label="Ustaw na podstawie zrzutu: wariant {v + 1}"
          disabled={variantFloorsFromFrame(diagnostics, v) === null}
          onclick={() => onSetFromFrame(v)}
        >
          Ustaw na podstawie zrzutu
        </Button>
        {#if variant.terms.length < MAX_MASK_TERMS && free.length > 0}
          <Button
            variant="ghost"
            size="sm"
            aria-label="Dodaj warunek: wariant {v + 1}"
            onclick={() => addTerm(v)}
          >
            <Plus /> Dodaj warunek
          </Button>
        {/if}
      </div>
    </section>
  {/each}

  {#if variants.length < MAX_MASK_VARIANTS}
    <Button variant="ghost" size="sm" class="justify-self-start" onclick={addVariant}>
      <Plus /> Dodaj wariant
    </Button>
  {/if}
</div>
