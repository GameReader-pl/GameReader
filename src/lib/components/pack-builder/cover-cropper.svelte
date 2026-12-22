<script lang="ts">
  import { untrack } from "svelte";
  import ZoomIn from "@lucide/svelte/icons/zoom-in";
  import ZoomOut from "@lucide/svelte/icons/zoom-out";
  import ImageIcon from "@lucide/svelte/icons/image";
  import X from "@lucide/svelte/icons/x";
  import Check from "@lucide/svelte/icons/check";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { Slider } from "#lib/components/ui/slider/index.ts";
  import type { CoverCrop, CoverFormat } from "#lib/bindings.ts";

  type Props = {
    sourcePath: string;
    onApply: (crop: CoverCrop, format: CoverFormat) => void;
    onCancel: () => void;
    onCropChange?: (crop: CoverCrop, format: CoverFormat) => void;
    loading?: boolean;
    packName?: string;
  };

  let {
    sourcePath,
    onApply,
    onCancel,
    onCropChange,
    loading = false,
    packName = "",
  }: Props = $props();

  const TARGET_W = 460;
  const TARGET_H = 215;

  let format = $state<CoverFormat>("Jpeg");
  let imgElement = $state<HTMLImageElement | null>(null);
  let containerElement = $state<HTMLDivElement | null>(null);
  let naturalW = $state(0);
  let naturalH = $state(0);
  let containerW = $state(0);
  let containerH = $state(0);
  /**
   * Zoom relative to the **frame**, not to the source's pixel grid: 100 % is
   * the scale at which the image exactly covers the 460×215 frame, whatever
   * the source measures. A 460×215 source therefore reads 100 % and fills the
   * frame, and 150 % means the author has cropped in to half the area.
   *
   * It used to mean "natural size" (1 source px = 1 CSS px), which is
   * meaningless here: the frame is a CSS box scaled to the column width, not
   * 460 device pixels, so a source *at* the target size rendered as a small
   * island inside a much larger frame — and once the load fitted it, the
   * readout claimed a nonsense number like 167 % for an untouched image.
   */
  let zoomPct = $state(100);
  // Top-left of the displayed image inside the container (px).
  let imgX = $state(0);
  let imgY = $state(0);
  let dragging = $state(false);
  let dragStart = $state({ x: 0, y: 0, imgX: 0, imgY: 0 });
  // Set by `onImageLoad`, cleared once a real (non-zero) container size has
  // been used to fit the image. `getBoundingClientRect` in `onImageLoad` is
  // often 0×0 — the container's `aspect-ratio` box can still be mid-layout
  // the instant the image's `load` event fires — so relying on it alone left
  // the fallback branch (100 % "natural size") stranding a near-target-size
  // source as a tiny image inside a much larger frame. The `ResizeObserver`
  // below reports the container's first real size and completes the fit.
  let pendingFit = $state(false);

  // Below 100 % the image no longer covers the frame, and a cover with bars
  // down its side is not a cover the author can ship — so filling *is* the
  // floor of the range rather than a point somewhere inside it.
  let zoomMin = 100;
  let zoomMax = 400;

  /** CSS px per source px at which the image exactly covers the frame. */
  let fitScale = $derived.by(() => {
    if (naturalW === 0 || naturalH === 0 || containerW === 0 || containerH === 0) return 1;
    return Math.max(containerW / naturalW, containerH / naturalH);
  });

  let scalePx = $derived((fitScale * zoomPct) / 100);
  let displayW = $derived(naturalW * scalePx);
  let displayH = $derived(naturalH * scalePx);

  // The visible container area, mapped back into source pixels.
  let cropRect = $derived.by(() => {
    if (scalePx <= 0) return null;
    const x = Math.max(0, Math.round(-imgX / scalePx));
    const y = Math.max(0, Math.round(-imgY / scalePx));
    const w = Math.min(naturalW - x, Math.round(containerW / scalePx));
    const h = Math.min(naturalH - y, Math.round(containerH / scalePx));
    return { x, y, width: Math.max(1, w), height: Math.max(1, h) };
  });

  let tooSmall = $derived(naturalW > 0 && (naturalW < TARGET_W || naturalH < TARGET_H));

  function clampImagePosition() {
    const minX = Math.min(0, containerW - displayW);
    const maxX = Math.max(0, containerW - displayW);
    imgX = Math.max(minX, Math.min(imgX, maxX));
    const minY = Math.min(0, containerH - displayH);
    const maxY = Math.max(0, containerH - displayH);
    imgY = Math.max(minY, Math.min(imgY, maxY));
  }

  /** Back to an untouched view: filling the frame (100 %), centred. A no-op
   * until both the image and a real container size are known. */
  function resetToFill() {
    if (containerW <= 0 || containerH <= 0 || naturalW <= 0 || naturalH <= 0) return;
    zoomPct = 100;
    const scale = Math.max(containerW / naturalW, containerH / naturalH);
    imgX = (containerW - naturalW * scale) / 2;
    imgY = (containerH - naturalH * scale) / 2;
    pendingFit = false;
  }

  function onImageLoad() {
    if (!imgElement) return;
    naturalW = imgElement.naturalWidth;
    naturalH = imgElement.naturalHeight;
    pendingFit = true;
    const rect = containerElement?.getBoundingClientRect();
    if (rect && rect.width > 0 && rect.height > 0) {
      containerW = rect.width;
      containerH = rect.height;
    }
    resetToFill();
  }

  // Keeps `containerW`/`H` current — the fallback for when `onImageLoad`'s
  // `getBoundingClientRect` read a still-collapsed box, and generally so a
  // window resize doesn't leave the crop rectangle mapped against a stale
  // container size.
  $effect(() => {
    if (!containerElement) return;
    const observed = containerElement;
    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      containerW = entry.contentRect.width;
      containerH = entry.contentRect.height;
      // Zoom is relative to the frame, so a resize keeps the author's chosen
      // crop tightness for free — only the pan offset needs re-clamping.
      if (pendingFit) resetToFill();
      else clampImagePosition();
    });
    ro.observe(observed);
    return () => ro.disconnect();
  });

  function handlePointerDown(e: PointerEvent) {
    if (loading) return;
    dragging = true;
    dragStart = { x: e.clientX, y: e.clientY, imgX, imgY };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    imgX = dragStart.imgX + (e.clientX - dragStart.x);
    imgY = dragStart.imgY + (e.clientY - dragStart.y);
  }

  function handlePointerUp() {
    if (!dragging) return;
    dragging = false;
    clampImagePosition();
  }

  function nudge(dx: number, dy: number) {
    imgX += dx;
    imgY += dy;
    clampImagePosition();
  }

  function onKeydown(e: KeyboardEvent) {
    if (loading) return;
    const step = 10;
    switch (e.key) {
      case "ArrowLeft":
        e.preventDefault();
        nudge(-step, 0);
        break;
      case "ArrowRight":
        e.preventDefault();
        nudge(step, 0);
        break;
      case "ArrowUp":
        e.preventDefault();
        nudge(0, -step);
        break;
      case "ArrowDown":
        e.preventDefault();
        nudge(0, step);
        break;
    }
  }

  function setZoom(nextPct: number) {
    const clamped = Math.max(zoomMin, Math.min(nextPct, zoomMax));
    const cx = containerW / 2;
    const cy = containerH / 2;
    const srcX = (cx - imgX) / scalePx;
    const srcY = (cy - imgY) / scalePx;
    const nextScale = (fitScale * clamped) / 100;
    zoomPct = clamped;
    imgX = cx - srcX * nextScale;
    imgY = cy - srcY * nextScale;
    clampImagePosition();
  }

  function apply() {
    if (!cropRect) return;
    onApply(cropRect, format);
  }

  // Report the live rectangle + format upward so the wizard can persist the
  // cover even when the author leaves the step without pressing "Zastosuj".
  $effect(() => {
    if (!cropRect) return;
    const crop = cropRect;
    const selectedFormat = format;
    // Parent callbacks may read and update their own reactive staging state.
    untrack(() => onCropChange?.(crop, selectedFormat));
  });
</script>

<div class="flex flex-col gap-3">
  <div class="studio-panel">
    <div class="studio-panel-heading">
      <div>
        <h3>Kadrowanie okładki</h3>
        <p>
          {#if naturalW > 0}
            Źródło {naturalW}×{naturalH} px → docelowo 460×215 px
            {tooSmall ? " · obraz mniejszy od docelowego — zostanie powiększony" : ""}
          {:else}
            Docelowy rozmiar 460×215 px
          {/if}
        </p>
      </div>
      <div class="studio-segmented" role="group" aria-label="Format zapisu">
        <button
          type="button"
          aria-pressed={format === "Jpeg"}
          onclick={() => (format = "Jpeg")}
          disabled={loading}
        >
          JPG
        </button>
        <button
          type="button"
          aria-pressed={format === "Png"}
          onclick={() => (format = "Png")}
          disabled={loading}
        >
          PNG
        </button>
      </div>
    </div>
    <div class="studio-crop-stage">
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        bind:this={containerElement}
        class="bg-surface/40 border-border-strong focus-visible:outline-accent relative mx-auto flex w-full max-w-3xl items-center justify-center overflow-hidden rounded border focus-visible:outline-2 focus-visible:outline-offset-2"
        style="aspect-ratio: 460 / 215;"
        aria-roledescription="Edytor kadru okładki"
        aria-label="Podgląd kadrowania okładki. Kliknij i użyj strzałek, aby przesunąć obraz."
        role="group"
        tabindex={0}
        onpointerdown={handlePointerDown}
        onpointermove={handlePointerMove}
        onpointerup={handlePointerUp}
        onpointercancel={handlePointerUp}
        onkeydown={onKeydown}
        aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown"
      >
        {#if sourcePath}
          <img
            bind:this={imgElement}
            src={sourcePath}
            alt="Źródło okładki"
            class="absolute max-w-none touch-none select-none"
            style="left: {imgX}px; top: {imgY}px; width: {displayW}px; height: {displayH}px; cursor: grab;"
            onload={onImageLoad}
            draggable={false}
          />
        {:else}
          <div class="text-foreground-muted flex flex-col items-center gap-1 text-sm">
            <ImageIcon class="size-8 opacity-40" />
            <span>Brak obrazu</span>
          </div>
        {/if}
        <span class="border-accent pointer-events-none absolute inset-3 rounded border">
          <span
            class="bg-background/70 text-accent-ink absolute -top-2 left-2 px-1 font-mono text-xs tracking-[0.14em] uppercase"
            >Bezpieczny obszar 460 × 215</span
          >
        </span>
        {#if packName}
          <div
            class="pointer-events-none absolute inset-x-0 bottom-0 flex h-8 items-center bg-black/65 px-2.5"
          >
            <span class="truncate text-sm text-white">{packName}</span>
          </div>
        {/if}
      </div>
    </div>

    <div class="studio-crop-zoom">
      <span class="shrink-0 text-sm font-medium">Zbliżenie</span>
      <Button
        variant="outline"
        size="icon"
        onclick={() => setZoom(zoomPct - 25)}
        disabled={loading || zoomPct <= zoomMin}
        aria-label="Pomniejsz"
      >
        <ZoomOut class="size-4" />
      </Button>
      <Slider
        min={zoomMin}
        max={zoomMax}
        step={5}
        value={zoomPct}
        onValueChange={(v) => setZoom(Number(v))}
        ariaLabel="Przybliżenie podglądu"
        class="flex-1"
      />
      <Button
        variant="outline"
        size="icon"
        onclick={() => setZoom(zoomPct + 25)}
        disabled={loading || zoomPct >= zoomMax}
        aria-label="Powiększ"
      >
        <ZoomIn class="size-4" />
      </Button>
      <Button
        variant="ghost"
        size="sm"
        onclick={resetToFill}
        disabled={loading || zoomPct === 100}
        data-tooltip="Wróć do pełnego kadru (100 %)"
      >
        Wypełnij
      </Button>
      <span class="studio-crop-readout">{Math.round(zoomPct)}%</span>
    </div>
  </div>

  <div class="flex flex-wrap items-center justify-between gap-3">
    <p class="text-foreground-muted text-sm">
      Kliknij kadr i użyj strzałek albo przeciągnij obraz, aby ustawić widok.
    </p>
    <div class="flex items-center gap-2">
      <Button variant="ghost" size="sm" onclick={onCancel} disabled={loading}>
        <X class="size-4" />
        Anuluj
      </Button>
      <Button variant="default" size="sm" onclick={apply} disabled={loading || !cropRect}>
        {#if loading}
          <span
            class="border-current size-4 animate-spin rounded-full border-2 border-t-transparent"
          ></span>
        {:else}
          <Check class="size-4" />
        {/if}
        Zapisz kadr
      </Button>
    </div>
  </div>
</div>
