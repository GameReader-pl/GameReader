<script lang="ts">
  import { tick } from "svelte";
  import { Button } from "$lib/components/ui/button/index.js";
  import { Input } from "$lib/components/ui/input/index.js";
  import { Popover } from "$lib/components/ui/popover/index.js";
  import {
    SIGNAL_SWATCHES,
    formatRgb,
    parseRgb,
    rgbCss,
    sameRgb,
    type ColorSwatch,
    type Rgb,
  } from "./signal-color";

  type Props = {
    value: Rgb;
    signalNumber: number;
    /** Accessible name; defaults to `Kolor <n>`. */
    colorLabel?: string;
    /** Replaces the swatch and RGB where the colour is already on screen. */
    triggerText?: string;
    onChange: (color: Rgb) => void;
  };

  let { value, signalNumber, colorLabel, triggerText, onChange }: Props = $props();

  let open = $state(false);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let contentEl = $state<HTMLDivElement | null>(null);
  let focusIdx = $state(0);
  let customDraft = $state("");
  // Live preview of the typed RGB; null while the draft is not a valid colour.
  const draftColor = $derived.by(() => {
    const rgb = parseRgb(customDraft);
    return rgb ? rgbCss(rgb) : null;
  });
  let customError = $state<string | null>(null);

  const text = $derived(formatRgb(value));
  const css = $derived(rgbCss(value));
  const selectedIdx = $derived(SIGNAL_SWATCHES.findIndex((swatch) => sameRgb(swatch.rgb, value)));
  const COLUMNS = 6;
  const label = $derived(colorLabel ?? `Kolor ${signalNumber}`);
  const customId = `signal-color-custom-${Math.random().toString(36).slice(2, 9)}`;
  const customErrorId = `${customId}-error`;
  const CUSTOM_ERROR = "Wpisz trzy liczby 0–255, np. 255/255/255.";

  function focusSwatch(index: number) {
    contentEl?.querySelectorAll<HTMLButtonElement>("[data-swatch]")[index]?.focus();
  }

  function close(restoreFocus: boolean) {
    open = false;
    if (restoreFocus) {
      void tick().then(() => triggerEl?.focus());
    }
  }

  function choose(swatch: ColorSwatch) {
    open = false;
    onChange([...swatch.rgb]);
    void tick().then(() => triggerEl?.focus());
  }

  function resetCustom() {
    customDraft = text;
    customError = null;
  }

  function onCustomInput(event: Event) {
    customDraft = (event.currentTarget as HTMLInputElement).value;
    const trimmed = customDraft.trim();
    customError = trimmed !== "" && parseRgb(trimmed) === null ? CUSTOM_ERROR : null;
  }

  function applyCustom() {
    const rgb = parseRgb(customDraft);
    if (!rgb) {
      customError = CUSTOM_ERROR;
      return;
    }
    customError = null;
    open = false;
    onChange(rgb);
    void tick().then(() => triggerEl?.focus());
  }

  function onCustomKeydown(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      applyCustom();
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
    }
  }

  function toggleOpen() {
    if (open) {
      open = false;
      return;
    }
    focusIdx = selectedIdx >= 0 ? selectedIdx : 0;
    resetCustom();
    open = true;
    void tick().then(() => focusSwatch(focusIdx));
  }

  function onPaletteKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      const swatch = SIGNAL_SWATCHES[focusIdx];
      if (swatch) choose(swatch);
      return;
    }

    const count = SIGNAL_SWATCHES.length;
    let next: number | null = null;
    switch (event.key) {
      case "ArrowRight":
        next = (focusIdx + 1) % count;
        break;
      case "ArrowLeft":
        next = (focusIdx - 1 + count) % count;
        break;
      case "ArrowDown":
        next = (focusIdx + COLUMNS) % count;
        break;
      case "ArrowUp":
        next = (focusIdx - COLUMNS + count) % count;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = count - 1;
        break;
    }
    if (next === null) return;
    event.preventDefault();
    focusIdx = next;
    focusSwatch(next);
  }
</script>

<button
  bind:this={triggerEl}
  type="button"
  class="border-border bg-surface/50 hover:bg-surface focus-visible:border-ring focus-visible:ring-ring/50 aria-expanded:bg-surface inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-1.5 outline-none transition-colors focus-visible:ring-3"
  aria-haspopup="dialog"
  aria-expanded={open}
  aria-label="{label}: {text}. Otwórz wybór koloru"
  title="{label}: {text}"
  onclick={toggleOpen}
>
  {#if triggerText}
    <span class="px-1 text-xs font-medium">{triggerText}</span>
  {:else}
    <span
      class="border-border-strong size-4 rounded-[3px] border shadow-[inset_0_0_0_1px_rgb(0_0_0_/_0.12)]"
      style="background-color: {css}"
    ></span>
    <span class="text-foreground-muted font-mono text-xs leading-none tabular-nums">{text}</span>
  {/if}
</button>

<Popover
  bind:open
  onClose={() => close(false)}
  placement="bottom-start"
  offset={6}
  ariaLabel={label}
  anchor={triggerEl}
  class="w-64 p-3.5"
>
  <div bind:this={contentEl} class="flex flex-col gap-3">
    <div class="flex items-center gap-3">
      <span
        class="border-border-strong size-9 shrink-0 rounded border"
        style="background-color: {css}"
        aria-hidden="true"
      ></span>
      <div class="flex min-w-0 flex-col">
        <span class="text-foreground truncate text-[13px] font-semibold">{label}</span>
        <span class="text-foreground-muted font-mono text-xs tabular-nums">{text}</span>
      </div>
    </div>

    <div
      class="grid grid-cols-6 gap-1.5"
      role="radiogroup"
      aria-label="Gotowe kolory"
      tabindex="-1"
      onkeydown={onPaletteKeydown}
    >
      {#each SIGNAL_SWATCHES as swatch, index (swatch.label)}
        {@const selected = sameRgb(swatch.rgb, value)}
        {@const swatchText = formatRgb(swatch.rgb)}
        <button
          type="button"
          data-swatch
          role="radio"
          aria-checked={selected}
          aria-label="{swatch.label} ({swatchText})"
          title="{swatch.label} · {swatchText}"
          tabindex={index === focusIdx ? 0 : -1}
          class="border-border-strong focus-visible:ring-ring aspect-square w-full rounded-sm border outline-none focus-visible:ring-2 {selected
            ? 'ring-foreground ring-2 ring-offset-2 ring-offset-[var(--popover)]'
            : 'hover:border-foreground/40'}"
          style="background-color: {rgbCss(swatch.rgb)}"
          onclick={() => choose(swatch)}
        ></button>
      {/each}
    </div>

    <div class="border-border flex flex-col gap-1.5 border-t pt-3">
      <label class="text-foreground-muted text-xs" for={customId}>Własny kolor (RGB)</label>
      <div class="flex items-center gap-1.5">
        <div class="relative min-w-0 flex-1">
          <span
            class="border-border-strong pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 rounded-[2px] border"
            style="background-color: {draftColor ?? 'transparent'}"
            aria-hidden="true"
          ></span>
          <Input
            id={customId}
            size="sm"
            class="pl-7 font-mono tabular-nums"
            spellcheck="false"
            autocomplete="off"
            placeholder="255/255/255"
            value={customDraft}
            invalid={customError !== null}
            aria-describedby={customError ? customErrorId : undefined}
            oninput={onCustomInput}
            onkeydown={onCustomKeydown}
          />
        </div>
        <Button variant="outline" size="sm" class="shrink-0 px-2.5" onclick={applyCustom}>
          Zastosuj
        </Button>
      </div>
      {#if customError}
        <p id={customErrorId} class="text-destructive text-xs" role="alert">
          {customError}
        </p>
      {/if}
    </div>
    <p class="text-foreground-subtle text-xs leading-snug">
      Dokładny odcień pobierzesz ze zrzutu przyciskiem obok.
    </p>
  </div>
</Popover>
