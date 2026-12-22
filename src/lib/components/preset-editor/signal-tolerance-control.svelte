<script lang="ts">
  import { onDestroy } from "svelte";
  import { Input } from "#lib/components/ui/input/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import { formatRgb, rgbCss } from "./signal-color";

  type Props = {
    color: readonly number[];
    tolerance: number;
    /** Accessible name of the number field, e.g. `Tolerancja koloru 1`. */
    label: string;
    /** `simple` says in words where the slider leads; `full` shows the range. */
    view?: "full" | "simple";
    onChange: (tolerance: number) => void;
    /**
     * Live highlight request: the colour and the tolerance being shown while
     * the control is hovered, focused or dragged; `null` when it is left.
     */
    onPreview?: (preview: { color: [number, number, number]; tolerance: number } | null) => void;
  };

  let { color, tolerance, label, view = "full", onChange, onPreview }: Props = $props();

  // Plain fields: they only decide whether to publish, nothing renders them.
  let hovered = false;
  let focused = false;
  let published = false;
  let wrapperEl = $state<HTMLDivElement | null>(null);

  // While dragging, the thumb, the number field, the range and the frame
  // highlight all follow the draft; only the commit (one backend preview run)
  // waits for release, so a drag does not queue a preview per pixel of travel.
  let draft = $state<number | null>(null);
  const shown = $derived(draft ?? tolerance);
  // Beyond half of the scale nearly every colour matches. The simple slider
  // spends its travel on the useful half unless the preset already goes past.
  const SIMPLE_MAX = 128;
  const sliderMax = $derived(view === "simple" && tolerance <= SIMPLE_MAX ? SIMPLE_MAX : 255);

  const low = $derived(color.slice(0, 3).map((c) => Math.max(0, c - shown)));
  const high = $derived(color.slice(0, 3).map((c) => Math.min(255, c + shown)));
  const rangeText = $derived(`${formatRgb(low)} – ${formatRgb(high)}`);

  function clampTolerance(value: number): number {
    return Math.max(0, Math.min(255, Math.round(value) || 0));
  }

  function publish(value: number = draft ?? tolerance) {
    if (!onPreview) return;
    const active = hovered || focused || draft !== null;
    if (!active && !published) return;
    published = active;
    onPreview(
      active ? { color: [color[0], color[1], color[2]], tolerance: clampTolerance(value) } : null,
    );
  }

  function commit(value: number) {
    const next = clampTolerance(value);
    draft = null;
    onChange(next);
    publish(next);
  }

  function setDraft(value: number) {
    draft = value;
    publish(value);
  }

  function onFocusOut(event: FocusEvent) {
    const next = event.relatedTarget;
    if (next instanceof Node && wrapperEl?.contains(next)) return;
    focused = false;
    publish();
  }

  onDestroy(() => {
    if (published) onPreview?.(null);
  });
</script>

<div
  bind:this={wrapperEl}
  class="flex w-full flex-col gap-1.5"
  role="presentation"
  onpointerenter={() => {
    hovered = true;
    publish();
  }}
  onpointerleave={() => {
    hovered = false;
    publish();
  }}
  onfocusin={() => {
    focused = true;
    publish();
  }}
  onfocusout={onFocusOut}
>
  {#if view === "simple"}
    <div class="flex items-center justify-between gap-2">
      <span class="text-sm">Tolerancja</span>
      {@render number()}
    </div>
    {@render slider()}
    <div class="text-foreground-muted flex justify-between gap-2 text-xs" aria-hidden="true">
      <span>tylko ten odcień</span>
      <span>także podobne</span>
    </div>
  {:else}
    <div class="flex items-center gap-2">
      <span class="text-foreground-muted w-20 shrink-0 text-xs">Tolerancja</span>
      {@render slider()}
      {@render number()}
    </div>
    <div class="flex items-center gap-2" title="Zakres dopasowania: {rangeText}">
      <span class="w-20 shrink-0"></span>
      <span
        class="border-border-strong h-2.5 min-w-0 flex-1 rounded-sm border"
        style="background: linear-gradient(to right, {rgbCss(low)}, {rgbCss(color)}, {rgbCss(
          high,
        )})"
        aria-hidden="true"
      ></span>
      <span class="text-foreground-muted w-max shrink-0 font-mono text-xs tabular-nums">
        {rangeText}
      </span>
    </div>
  {/if}
</div>

{#snippet number()}
  <Input
    type="number"
    size="sm"
    class="w-16 shrink-0"
    min={0}
    max={255}
    value={shown}
    aria-label={label}
    oninput={(e) => commit(Number((e.target as HTMLInputElement).value))}
  />
{/snippet}

{#snippet slider()}
  <Slider
    class="min-w-0 flex-1"
    type="single"
    min={0}
    max={sliderMax}
    step={1}
    value={shown}
    commitOnRelease
    ariaLabel="Suwak — {label}"
    onValueInput={(v) => setDraft(v as number)}
    onValueChange={(v) => commit(v as number)}
  />
{/snippet}
