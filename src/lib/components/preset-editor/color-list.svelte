<script module lang="ts">
  export type ColorFigure = {
    /** Short reading on the active screenshot, e.g. `3,5% obszaru`. */
    text: string;
    title: string;
    /** Why this colour alone makes the mask skip the screenshot. */
    problem: string | null;
  };
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import Plus from "@lucide/svelte/icons/plus";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import { Button } from "#lib/components/ui/button/index.ts";
  import RecentSampleNote from "./recent-sample-note.svelte";
  import SampleButton from "./sample-button.svelte";
  import SignalColorPicker from "./signal-color-picker.svelte";
  import SignalToleranceControl from "./signal-tolerance-control.svelte";
  import { colorModelOf } from "./color-model";
  import { colorOptionsInUse } from "./mask-summary";
  import { formatRgb, rgbCss } from "./signal-color";
  import { withLegacyTolerance } from "./signal-fit";
  import type { RecentSample } from "./preset-editor-state.svelte";
  import type { SubtitleSignal } from "#lib/bindings.ts";

  type Props = {
    colors: readonly SubtitleSignal[];
    /** Accessible list name. */
    label: string;
    /** Name of one colour, e.g. `Kolor 1`. */
    itemName: (idx: number) => string;
    /** Its genitive, e.g. `koloru 1`. */
    itemGenitive: (idx: number) => string;
    selected: number;
    figure?: (idx: number) => ColorFigure | null;
    sampleLabel: string;
    /** Accessible name of "Dodaj ręcznie". */
    manualLabel: string;
    /** The rarer options of the selected colour, folded inside its row. */
    options: Snippet<[number]>;
    /** The main action of its section is filled while the list is empty. */
    primary?: boolean;
    /** Index being sampled; equal to the list length while adding a colour. */
    samplingIdx: number | null;
    recentSample: RecentSample | null;
    canSample: boolean;
    onSelect: (idx: number) => void;
    onChange: (idx: number, signal: SubtitleSignal) => void;
    onRemove: (idx: number) => void;
    onAppend: () => void;
    /** Samples an existing colour again, keeping its other settings. */
    onResample: (idx: number) => void;
    onAddManually: () => void;
    onCancelSampling: () => void;
    onMatchPreview: (signal: SubtitleSignal | null) => void;
  };
  let {
    colors,
    label,
    itemName,
    itemGenitive,
    selected,
    figure = () => null,
    sampleLabel,
    manualLabel,
    options,
    primary = false,
    samplingIdx,
    recentSample,
    canSample,
    onSelect,
    onChange,
    onRemove,
    onAppend,
    onResample,
    onAddManually,
    onCancelSampling,
    onMatchPreview,
  }: Props = $props();

  const id = $props.id();
  const appending = $derived(samplingIdx === colors.length);

  // A colour judged per channel has its sliders among the options, so those
  // start open. After that the author's last choice holds for every colour.
  let picked = $state<boolean | null>(null);
  const expanded = $derived(
    picked ?? (colors[selected] !== undefined && colorModelOf(colors[selected]) !== "cube"),
  );

  // "Pobierz ponownie" goes away with its row, so its sample ends too.
  function endResample() {
    if (samplingIdx !== null && !appending) onCancelSampling();
  }

  function select(idx: number) {
    if (idx !== selected) endResample();
    onSelect(idx);
  }

  function addManually() {
    onCancelSampling();
    onAddManually();
  }
</script>

<div class="grid min-w-0 gap-2">
  {#if colors.length > 0}
    <ul class="grid gap-1" aria-label={label}>
      {#each colors as color, idx (idx)}
        {@const name = itemName(idx)}
        {@const reading = figure(idx)}
        {@const active = idx === selected}
        <li class="rounded-md {active ? 'bg-surface' : ''}">
          <div class="flex items-center gap-1 pr-1">
            <button
              type="button"
              class="hover:bg-surface focus-visible:ring-ring flex min-h-10 min-w-0 flex-1 items-center gap-2 rounded-md px-2 text-left outline-none focus-visible:ring-2"
              aria-label="{name}: {formatRgb(color.color)}"
              aria-pressed={active}
              onclick={() => select(idx)}
            >
              {#if colors.length > 1}
                <span class="text-foreground-muted w-3 shrink-0 text-xs tabular-nums"
                  >{idx + 1}</span
                >
              {/if}
              <span
                class="border-border-strong size-5 shrink-0 rounded border"
                style="background-color: {rgbCss(color.color)}"
              ></span>
              <span class="text-sm tabular-nums">{formatRgb(color.color)}</span>
              {#if reading}
                <span
                  class="ml-auto flex items-center gap-1 text-xs tabular-nums {reading.problem
                    ? 'text-warning'
                    : 'text-foreground-muted'}"
                  title={reading.title}
                >
                  {#if reading.problem}
                    <CircleAlert class="size-3.5" aria-hidden="true" />
                  {/if}
                  {reading.text}
                </span>
              {/if}
            </button>
            <Button
              variant="ghost"
              size="icon-sm"
              class="hover:text-destructive shrink-0"
              aria-label="Usuń: {name}"
              onclick={() => onRemove(idx)}
            >
              <Trash2 />
            </Button>
          </div>
          {#if active}
            {@const used = colorOptionsInUse(color)}
            <div class="grid gap-2 px-2 pb-2">
              <div class="flex flex-wrap items-center gap-2">
                <SampleButton
                  label="Pobierz ponownie"
                  ariaLabel="Pobierz ponownie ze zrzutu: {name}"
                  active={samplingIdx === idx}
                  disabled={!canSample}
                  onStart={() => onResample(idx)}
                  onCancel={onCancelSampling}
                />
                <SignalColorPicker
                  value={color.color}
                  signalNumber={idx + 1}
                  colorLabel="Zmień: {name}"
                  triggerText="Zmień kolor"
                  onChange={(rgb) =>
                    onChange(idx, withLegacyTolerance({ ...color, color: [...rgb] }))}
                />
              </div>
              {#if colorModelOf(color) === "cube"}
                <SignalToleranceControl
                  view="simple"
                  color={color.color}
                  tolerance={color.tolerance}
                  label="Tolerancja {itemGenitive(idx)}"
                  onChange={(tolerance) => onChange(idx, { ...color, tolerance })}
                  onPreview={(p) =>
                    onMatchPreview(p ? { ...color, color: p.color, tolerance: p.tolerance } : null)}
                />
              {/if}
              <button
                type="button"
                class="text-foreground-muted hover:text-foreground focus-visible:ring-ring flex min-h-7 items-center gap-1 justify-self-start rounded text-xs outline-none focus-visible:ring-2"
                aria-expanded={expanded}
                aria-controls="{id}-options"
                onclick={() => (picked = !expanded)}
              >
                <ChevronDown class="size-3.5 {expanded ? 'rotate-180' : ''}" aria-hidden="true" />
                Więcej opcji{used.length > 0 ? `: ${used.join(", ")}` : ""}
              </button>
              <div id="{id}-options" hidden={!expanded}>
                {#if expanded}{@render options(idx)}{/if}
              </div>
            </div>
          {/if}
          {#if recentSample?.signalIdx === idx}
            <div class="px-2 pb-2"><RecentSampleNote sample={recentSample} /></div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <div class="flex flex-wrap items-center gap-1">
    <SampleButton
      label={sampleLabel}
      variant={primary && colors.length === 0 ? "default" : "outline"}
      active={appending}
      disabled={!canSample}
      onStart={onAppend}
      onCancel={onCancelSampling}
    />
    <Button variant="ghost" size="sm" aria-label={manualLabel} onclick={addManually}>
      <Plus /> Dodaj ręcznie
    </Button>
  </div>
  {#if !canSample}
    <p class="text-foreground-muted text-xs">Wczytaj zrzut z gry, aby pobrać z niego kolor.</p>
  {:else if appending}
    <p class="text-foreground-muted text-xs" role="status">
      Kliknij wybrany kolor na zrzucie. Esc anuluje.
    </p>
  {/if}
</div>
