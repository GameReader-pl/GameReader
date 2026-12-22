<script lang="ts">
  import { Switch } from "#lib/components/ui/switch/index.ts";
  import ChoiceChips from "./choice-chips.svelte";
  import SignalChannelSlider from "./signal-channel-slider.svelte";
  import SignalColorPicker from "./signal-color-picker.svelte";
  import HelpHint from "./help-hint.svelte";
  import { MAX_OUTLINE_RADIUS } from "./color-model";
  import type { OutlineRule } from "#lib/bindings.ts";

  type Props = {
    outline: OutlineRule | null;
    /** 1-based signal number, used in every accessible name. */
    number: number;
    onChange: (outline: OutlineRule | null) => void;
    /** The rule being dragged, live; `null` once the drag ends. */
    onDraft?: (outline: OutlineRule | null) => void;
  };

  let { outline, number, onChange, onDraft }: Props = $props();

  /** A dark or light edge one pixel away: what most subtitle outlines are. */
  const DEFAULT_OUTLINE: OutlineRule = {
    color: null,
    tolerance: 0,
    min_contrast: 80,
    radius: 1,
  };

  const RADII = Array.from({ length: MAX_OUTLINE_RADIUS }, (_, i) => ({
    value: i + 1,
    label: `${i + 1} px`,
  }));
  const KINDS = [
    { value: "contrast", label: "Kontrast", title: "Sąsiad jaśniejszy lub ciemniejszy o próg" },
    { value: "color", label: "Kolor", title: "Sąsiad w kolorze obrysu" },
  ] as const;

  function patch(next: Partial<OutlineRule>) {
    if (outline) onChange({ ...outline, ...next });
  }

  function draft(next: Partial<OutlineRule> | null) {
    if (!onDraft || !outline) return;
    onDraft(next ? { ...outline, ...next } : null);
  }
</script>

<div class="flex flex-col gap-1.5">
  <div class="flex items-center gap-2">
    <Switch
      checked={outline !== null}
      aria-label="Wymagaj obrysu koloru {number}"
      onCheckedChange={(on) => onChange(on ? { ...DEFAULT_OUTLINE } : null)}
    />
    <span class="text-xs whitespace-nowrap">Wymagaj obrysu</span>
    <HelpHint
      topic="Wymagaj obrysu"
      text="Liczy się tylko piksel, który ma obok obrys lub cień — płaska plama w kolorze napisu (niebo, śnieg) odpada. Kontrast: sąsiad jaśniejszy lub ciemniejszy o próg. Kolor: sąsiad w kolorze obrysu."
    />
  </div>
  {#if outline}
    <ChoiceChips
      caption="Promień"
      groupLabel="Promień obrysu koloru {number}"
      options={RADII}
      value={outline.radius}
      onChange={(radius) => patch({ radius })}
    />
    <ChoiceChips
      caption="Obrys"
      groupLabel="Rodzaj obrysu koloru {number}"
      options={KINDS}
      value={outline.color ? "color" : "contrast"}
      onChange={(kind) => patch({ color: kind === "color" ? [0, 0, 0] : null })}
    />
    {#if outline.color}
      <div class="flex items-center gap-2">
        <span class="text-foreground-muted w-20 shrink-0 text-xs">Kolor obrysu</span>
        <SignalColorPicker
          value={outline.color}
          signalNumber={number}
          colorLabel="Kolor obrysu dla koloru {number}"
          onChange={(color) => patch({ color: [...color] })}
        />
      </div>
      <SignalChannelSlider
        label="Tolerancja"
        ariaLabel="Tolerancja obrysu koloru {number}"
        value={outline.tolerance ?? 0}
        max={255}
        onChange={(tolerance) => patch({ tolerance })}
        onDraft={(tolerance) => draft(tolerance === null ? null : { tolerance })}
      />
    {:else}
      <SignalChannelSlider
        label="Kontrast"
        ariaLabel="Minimalny kontrast obrysu koloru {number}"
        value={outline.min_contrast ?? 0}
        max={255}
        onChange={(min_contrast) => patch({ min_contrast })}
        onDraft={(min_contrast) => draft(min_contrast === null ? null : { min_contrast })}
      />
    {/if}
  {/if}
</div>
