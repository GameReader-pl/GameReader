<script lang="ts" module>
  export type CanvasLook = "area" | "compare" | "mask";
</script>

<script lang="ts">
  import ScanSearch from "@lucide/svelte/icons/scan-search";
  import ZoomIn from "@lucide/svelte/icons/zoom-in";
  import ZoomOut from "@lucide/svelte/icons/zoom-out";
  import { Button } from "$lib/components/ui/button/index.js";
  import { MAX_ZOOM, type CanvasZoom } from "./canvas-zoom.svelte";

  type Props = {
    zoom: CanvasZoom;
    look: CanvasLook;
    /** The looks that show something for the active area. */
    looks: CanvasLook[];
    canShowArea: boolean;
    onLook: (look: CanvasLook) => void;
    onShowArea: () => void;
  };
  let { zoom, look, looks, canShowArea, onLook, onShowArea }: Props = $props();

  const percent = $derived(Math.round(zoom.zoom * 100));

  const LOOK: Record<CanvasLook, { label: string; tooltip: string }> = {
    area: { label: "Ramka", tooltip: "Zrzut z ramką, którą możesz zmieniać" },
    compare: { label: "Przed i po", tooltip: "Porównaj obraz przed obróbką i po niej" },
    mask: { label: "Maska", tooltip: "Pokaż miejsca, które pasują do szukanych kolorów" },
  };
</script>

<div class="flex items-center gap-0.5" role="group" aria-label="Powiększenie zrzutu">
  <Button
    variant="ghost"
    size="icon-sm"
    aria-label="Pomniejsz"
    data-tooltip="Pomniejsz (Ctrl + kółko myszy)"
    disabled={!zoom.zoomed}
    onclick={() => zoom.out()}
  >
    <ZoomOut />
  </Button>
  <Button
    variant="ghost"
    size="sm"
    class="min-w-13 px-1 tabular-nums"
    aria-label="Pokaż cały zrzut, teraz {percent}%"
    data-tooltip="Pokaż cały zrzut"
    onclick={() => zoom.reset()}
  >
    {percent}%
  </Button>
  <Button
    variant="ghost"
    size="icon-sm"
    aria-label="Powiększ"
    data-tooltip="Powiększ (Ctrl + kółko myszy)"
    disabled={zoom.zoom >= MAX_ZOOM}
    onclick={() => zoom.in()}
  >
    <ZoomIn />
  </Button>
  <Button
    variant="ghost"
    size="sm"
    aria-label="Pokaż ramkę z bliska"
    data-tooltip="Pokaż ramkę z bliska"
    disabled={!canShowArea}
    onclick={onShowArea}
  >
    <ScanSearch />
    <span class="hidden @min-[62rem]:inline">Zbliż ramkę</span>
  </Button>
</div>

<!-- One look is no choice; the others appear once there is something to show. -->
{#if looks.length > 1}
  <div
    class="border-border flex overflow-hidden rounded-md border"
    role="group"
    aria-label="Widok zrzutu"
  >
    {#each looks as option (option)}
      <button
        type="button"
        class="focus-visible:ring-ring min-h-7 px-2.5 text-xs whitespace-nowrap outline-none transition-colors focus-visible:ring-2 focus-visible:ring-inset {look ===
        option
          ? 'bg-accent-soft text-foreground font-medium'
          : 'text-foreground-muted hover:bg-surface hover:text-foreground'}"
        aria-pressed={look === option}
        data-tooltip={LOOK[option].tooltip}
        onclick={() => onLook(option)}>{LOOK[option].label}</button
      >
    {/each}
  </div>
{/if}
