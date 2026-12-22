<script lang="ts">
  import { onDestroy } from "svelte";
  import { TriangleAlert } from "@lucide/svelte";
  import ChoiceChips from "./choice-chips.svelte";
  import SignalChannelSlider from "./signal-channel-slider.svelte";
  import SignalOutlineControl from "./signal-outline-control.svelte";
  import SignalToleranceControl from "./signal-tolerance-control.svelte";
  import { MAX_HUE_TOLERANCE, colorModelOf, type ColorModel } from "./color-model";
  import { hsvTargetIsGrey, withColorModel, withLegacyTolerance } from "./signal-fit";
  import type { HsvTolerance, SubtitleSignal } from "#lib/bindings.ts";

  type Props = {
    signal: SubtitleSignal;
    /** Genitive name for accessible labels, e.g. `koloru 1`. */
    name: string;
    /** Accessible name of the single tolerance; defaults to `Tolerancja <name>`. */
    toleranceLabel?: string;
    /** Off where the single tolerance is already shown next to the colour. */
    showTolerance?: boolean;
    /** 1-based number, used by the outline control. */
    number: number;
    /** Models the author may pick; a list that cannot use HSV omits it. */
    models?: readonly ColorModel[];
    /** Whether the outline rule applies to this list (mask signals only). */
    showOutline?: boolean;
    /** Commits a new signal: model switch, slider release or typed value. */
    onChange: (signal: SubtitleSignal) => void;
    /**
     * Live highlight request: the signal as shown while the controls are
     * hovered, focused or dragged; `null` when they are left.
     */
    onPreview?: (signal: SubtitleSignal | null) => void;
  };

  let {
    signal,
    name,
    toleranceLabel,
    showTolerance = true,
    number,
    models = ["cube", "rgb", "hsv"],
    showOutline = false,
    onChange,
    onPreview,
  }: Props = $props();

  const MODEL_OPTIONS: Record<ColorModel, { label: string; title: string }> = {
    cube: { label: "Razem", title: "Jedna tolerancja dla R, G i B" },
    rgb: { label: "R/G/B", title: "Osobna tolerancja dla każdego kanału" },
    hsv: { label: "HSV", title: "Odcień, nasycenie i jasność dla wyrazistych kolorów" },
  };
  const CHANNELS = ["R", "G", "B"] as const;

  const model = $derived(colorModelOf(signal));
  const options = $derived(models.map((value) => ({ value, ...MODEL_OPTIONS[value] })));

  // Hover/focus/drag tracking for the per-channel and outline controls. The
  // single-tolerance control tracks itself, so this region excludes it.
  let hovered = false;
  let focused = false;
  let published = false;
  let regionEl = $state<HTMLDivElement | null>(null);
  let draft = $state<SubtitleSignal | null>(null);
  const shown = $derived(draft ?? signal);

  function publish(current: SubtitleSignal = draft ?? signal) {
    if (!onPreview) return;
    const active = hovered || focused || draft !== null;
    if (!active && !published) return;
    published = active;
    onPreview(active ? current : null);
  }

  function commit(next: SubtitleSignal) {
    draft = null;
    const synced = { ...withLegacyTolerance(next) };
    // An outline switched off leaves no key behind, like a preset without one.
    if (synced.outline == null) delete synced.outline;
    onChange(synced);
    publish(synced);
  }

  function setDraft(next: SubtitleSignal | null) {
    draft = next;
    publish();
  }

  function withRgb(i: number, value: number): SubtitleSignal {
    const channels = [...(signal.tolerance_rgb ?? [0, 0, 0])] as [number, number, number];
    channels[i] = value;
    return { ...signal, tolerance_rgb: channels };
  }

  function withHsv(key: keyof HsvTolerance, value: number): SubtitleSignal {
    const hsv = signal.hsv ?? { hue: 0, saturation: 0, value: 0 };
    return { ...signal, hsv: { ...hsv, [key]: value } };
  }

  function onFocusOut(event: FocusEvent) {
    const next = event.relatedTarget;
    if (next instanceof Node && regionEl?.contains(next)) return;
    focused = false;
    publish();
  }

  onDestroy(() => {
    if (published) onPreview?.(null);
  });
</script>

<div class="flex min-w-0 flex-col gap-3">
  {#if options.length > 1}
    <ChoiceChips
      caption="Kanały"
      groupLabel="Model koloru {name}"
      {options}
      value={model}
      onChange={(next) => onChange(withColorModel(signal, next))}
    />
    {#if model === "hsv"}
      <p class="text-foreground-muted text-xs">{MODEL_OPTIONS.hsv.title}.</p>
    {/if}
  {/if}
  {#if model === "cube" && showTolerance}
    <SignalToleranceControl
      color={signal.color}
      tolerance={signal.tolerance}
      label={toleranceLabel ?? `Tolerancja ${name}`}
      onChange={(tolerance) => onChange({ ...signal, tolerance })}
      onPreview={onPreview &&
        ((p) => onPreview(p ? { ...signal, color: p.color, tolerance: p.tolerance } : null))}
    />
  {/if}
  <div
    bind:this={regionEl}
    class="flex flex-col gap-1.5"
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
    {#if model === "rgb"}
      {#each CHANNELS as channel, i (channel)}
        <SignalChannelSlider
          label="Tolerancja {channel}"
          ariaLabel="Tolerancja {channel} {name}"
          value={shown.tolerance_rgb?.[i] ?? 0}
          max={255}
          onChange={(v) => commit(withRgb(i, v))}
          onDraft={(v) => setDraft(v === null ? null : withRgb(i, v))}
        />
      {/each}
    {:else if model === "hsv"}
      <SignalChannelSlider
        label="Odcień ±°"
        ariaLabel="Tolerancja odcienia {name}"
        value={shown.hsv?.hue ?? 0}
        max={MAX_HUE_TOLERANCE}
        onChange={(v) => commit(withHsv("hue", v))}
        onDraft={(v) => setDraft(v === null ? null : withHsv("hue", v))}
      />
      <SignalChannelSlider
        label="Nasycenie ±"
        ariaLabel="Tolerancja nasycenia {name}"
        value={shown.hsv?.saturation ?? 0}
        max={255}
        onChange={(v) => commit(withHsv("saturation", v))}
        onDraft={(v) => setDraft(v === null ? null : withHsv("saturation", v))}
      />
      <SignalChannelSlider
        label="Jasność ±"
        ariaLabel="Tolerancja jasności {name}"
        value={shown.hsv?.value ?? 0}
        max={255}
        onChange={(v) => commit(withHsv("value", v))}
        onDraft={(v) => setDraft(v === null ? null : withHsv("value", v))}
      />
      {#if hsvTargetIsGrey(signal)}
        <p class="flex items-start gap-1 text-xs leading-snug text-warning">
          <TriangleAlert class="mt-px h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          Prawie szary kolor: odcień niewiele tu znaczy, lepsza będzie tolerancja R/G/B.
        </p>
      {/if}
    {/if}
    {#if showOutline}
      <SignalOutlineControl
        outline={signal.outline ?? null}
        {number}
        onChange={(outline) => commit({ ...signal, outline })}
        onDraft={(outline) => setDraft(outline === null ? null : { ...signal, outline })}
      />
    {/if}
  </div>
</div>
