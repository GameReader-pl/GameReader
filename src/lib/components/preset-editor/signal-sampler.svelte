<script lang="ts" module>
  import type { SampleSize } from "./pixel-sampling";

  // The sample size is a working preference: it survives across sampling
  // sessions (each one remounts this component) for the life of the page.
  let rememberedSampleSize: SampleSize = 1;
  let rememberedShowMatches = true;
</script>

<script lang="ts">
  import { onMount, tick } from "svelte";
  import Loader2 from "@lucide/svelte/icons/loader-2";
  import Pipette from "@lucide/svelte/icons/pipette";
  import X from "@lucide/svelte/icons/x";
  import MatchOverlay from "./match-overlay.svelte";
  import { clientToImagePixel, type FitRect, type PixelRect } from "./roi-geometry";
  import { formatRgb, rgbCss, type Rgb } from "./signal-color";
  import type { SubtitleSignal } from "#lib/bindings.ts";
  import { colorModelOf, describeTolerance } from "./color-model";
  import { fitPoints, withSample, type SignalFit } from "./signal-fit";
  import {
    LOUPE_RADIUS,
    SAMPLE_SIZES,
    blockColors,
    clampPixelRect,
    loupeCells,
    medianColor,
    sampleArea,
    sampleFromBuffer,
    type FrameBuffer,
  } from "./pixel-sampling";

  type Props = {
    token: number;
    imageSrc: string;
    imageWidth: number;
    imageHeight: number;
    fit: FitRect;
    containerEl: HTMLElement | null;
    containerW: number;
    containerH: number;
    /** Target shown in the banner, e.g. `Kolor 2`. */
    target: string;
    /** The target's colour when sampling started, shown beside the live pick. */
    currentColor?: Rgb | null;
    /** The target signal (colour model, outline) for the live match highlight. */
    currentSignal?: SubtitleSignal | null;
    /** The active ROI in source pixels; the match highlight is limited to it. */
    roiRect?: PixelRect | null;
    /** `fit` is set only by a multi-point sample (see `fitPoints`). */
    onSample: (token: number, color: Rgb, fit: SignalFit | null) => void;
    onCancel: () => void;
  };

  let {
    token,
    imageSrc,
    imageWidth,
    imageHeight,
    fit,
    containerEl,
    containerW,
    containerH,
    target,
    currentColor = null,
    currentSignal = null,
    roiRect = null,
    onSample,
    onCancel,
  }: Props = $props();

  type SamplingStatus = "loading" | "ready" | "error";
  type SampledPoint = { x: number; y: number; color: Rgb };

  const LOUPE_CELL_PX = 9;
  const LOUPE_SIDE = LOUPE_RADIUS * 2 + 1;
  const SIZE_LABEL: Record<SampleSize, string> = { 1: "1 px", 3: "3×3", 5: "5×5" };

  let status = $state<SamplingStatus>("loading");
  let errorMessage = $state<string | null>(null);
  let cursor = $state<{ x: number; y: number } | null>(null);
  let surfaceEl = $state<HTMLDivElement | null>(null);
  let sourceContext: CanvasRenderingContext2D | null = null;
  // Full-frame RGBA copy for the loupe, the live colour readout and the match
  // highlight. `null` when the read failed; sampling itself never uses it.
  let frame = $state.raw<FrameBuffer | null>(null);
  let sampleSize = $state<SampleSize>(rememberedSampleSize);
  let showMatches = $state(rememberedShowMatches);
  let points = $state<SampledPoint[]>([]);
  let matchRatio = $state<number | null>(null);

  const helpId = `signal-sampler-help-${Math.random().toString(36).slice(2, 9)}`;

  function percentStyle(x: number, y: number): string {
    return `left: ${((x + 0.5) / imageWidth) * 100}%; top: ${((y + 0.5) / imageHeight) * 100}%`;
  }

  const markerStyle = $derived(cursor ? percentStyle(cursor.x, cursor.y) : "display: none");
  const hoverColor = $derived(
    frame && cursor ? sampleFromBuffer(frame, cursor.x, cursor.y, sampleSize) : null,
  );
  const baseSignal = $derived<SubtitleSignal>(currentSignal ?? { color: [0, 0, 0], tolerance: 0 });
  const model = $derived(colorModelOf(baseSignal));
  const pointsResult = $derived(
    points.length > 0
      ? fitPoints(
          points.map((point) => point.color),
          model,
        )
      : null,
  );
  // What the highlight shows: the pending multi-point result, else the pixel
  // under the cursor in the target's current colour model and outline rule.
  const previewSignal = $derived.by(() => {
    if (pointsResult) return withSample(baseSignal, pointsResult.color, pointsResult.fit);
    return hoverColor ? withSample(baseSignal, hoverColor, null) : null;
  });
  const loupe = $derived(frame && cursor ? loupeCells(frame, cursor.x, cursor.y) : null);
  const loupeStyle = $derived.by(() => {
    if (!cursor) return "display: none";
    // Keep the loupe inside the image: flip it to the other side of the
    // cursor near the right and top edges.
    const flipX = cursor.x / imageWidth > 0.6;
    const flipY = cursor.y / imageHeight < 0.35;
    const dx = flipX ? "calc(-100% - 18px)" : "18px";
    const dy = flipY ? "18px" : "calc(-100% - 18px)";
    return `${percentStyle(cursor.x, cursor.y)}; transform: translate(${dx}, ${dy})`;
  });
  const roiPx = $derived(roiRect ? clampPixelRect(roiRect, imageWidth, imageHeight) : null);
  const roiStyle = $derived(
    roiPx
      ? `left: ${(roiPx.x / imageWidth) * 100}%; top: ${(roiPx.y / imageHeight) * 100}%; width: ${(roiPx.width / imageWidth) * 100}%; height: ${(roiPx.height / imageHeight) * 100}%`
      : "display: none",
  );
  const matchPercent = $derived(
    matchRatio === null
      ? null
      : (matchRatio * 100).toLocaleString("pl-PL", { maximumFractionDigits: 1 }),
  );

  /**
   * Decode the full raw frame once and draw it 1:1 into a canvas of the
   * source dimensions. Sampling then reads source pixels, never the scaled
   * preview — the letterboxed view is only a coordinate surface.
   */
  $effect(() => {
    const src = imageSrc;
    const width = imageWidth;
    const height = imageHeight;
    let cancelled = false;
    status = "loading";
    errorMessage = null;
    cursor = null;
    sourceContext = null;
    frame = null;
    points = [];

    const image = new Image();
    image.onload = () => {
      if (cancelled) return;
      try {
        const naturalWidth = image.naturalWidth || image.width;
        const naturalHeight = image.naturalHeight || image.height;
        if (naturalWidth !== width || naturalHeight !== height) {
          throw new Error("Wymiary zrzutu nie zgadzają się z obrazem. Wczytaj zrzut ponownie.");
        }
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const context = canvas.getContext("2d", { willReadFrequently: true });
        if (!context) throw new Error("Canvas 2D nie jest dostępny w tej przeglądarce.");
        context.drawImage(image, 0, 0);
        sourceContext = context;
        frame = readFrame(context, width, height);
        cursor = { x: Math.floor(width / 2), y: Math.floor(height / 2) };
        status = "ready";
        void tick().then(() => surfaceEl?.focus());
      } catch (error) {
        status = "error";
        errorMessage = error instanceof Error ? error.message : "Nie udało się odczytać zrzutu.";
      }
    };
    image.onerror = () => {
      if (cancelled) return;
      status = "error";
      errorMessage = "Nie udało się odczytać zrzutu. Anuluj pobieranie i spróbuj ponownie.";
    };
    image.src = src;

    return () => {
      cancelled = true;
      image.onload = null;
      image.onerror = null;
    };
  });

  /** The live aids are optional: a failed or short read just hides them. */
  function readFrame(
    context: CanvasRenderingContext2D,
    width: number,
    height: number,
  ): FrameBuffer | null {
    try {
      const data = context.getImageData(0, 0, width, height).data;
      return data.length === width * height * 4 ? { data, width, height } : null;
    } catch {
      return null;
    }
  }

  onMount(() => {
    function cancelOnEscape(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    }
    window.addEventListener("keydown", cancelOnEscape, true);
    return () => window.removeEventListener("keydown", cancelOnEscape, true);
  });

  function pixelAt(clientX: number, clientY: number): { x: number; y: number } | null {
    if (!containerEl || status !== "ready") return null;
    return clientToImagePixel(
      clientX,
      clientY,
      containerEl.getBoundingClientRect(),
      containerW,
      containerH,
      fit,
      imageWidth,
      imageHeight,
    );
  }

  /** Median colour of the sample square, read straight from the source canvas. */
  function readSample(pixel: { x: number; y: number }): Rgb | null {
    if (!sourceContext) return null;
    try {
      const area = sampleArea(pixel.x, pixel.y, sampleSize, imageWidth, imageHeight);
      const data = sourceContext.getImageData(area.x, area.y, area.width, area.height).data;
      const colors = blockColors(data, area.width * area.height);
      if (colors.length === 0) throw new Error("empty sample");
      return medianColor(colors);
    } catch {
      status = "error";
      errorMessage = "Nie udało się odczytać piksela. Anuluj próbkowanie i spróbuj ponownie.";
      return null;
    }
  }

  /** Adds one point to the multi-point set without writing anything yet. */
  function addPoint(pixel: { x: number; y: number }) {
    const color = readSample(pixel);
    if (color) points = [...points, { ...pixel, color }];
  }

  /**
   * Samples `pixel` and writes. With pending points the pixel joins them and
   * the set is written as one colour + tolerance; otherwise it is a plain
   * single-pixel sample that keeps the target's tolerance.
   */
  function pick(pixel: { x: number; y: number }) {
    const color = readSample(pixel);
    if (!color) return;
    if (points.length === 0) {
      onSample(token, color, null);
      return;
    }
    const result = fitPoints([...points.map((point) => point.color), color], model);
    onSample(token, result.color, result.fit);
  }

  function applyPoints() {
    if (!pointsResult) return;
    onSample(token, pointsResult.color, pointsResult.fit);
  }

  function clearPoints() {
    points = [];
    surfaceEl?.focus();
  }

  function setSampleSize(size: SampleSize) {
    sampleSize = size;
    rememberedSampleSize = size;
    surfaceEl?.focus();
  }

  function toggleMatches() {
    showMatches = !showMatches;
    rememberedShowMatches = showMatches;
    surfaceEl?.focus();
  }

  function onMouseMove(event: MouseEvent) {
    // Keep the last valid source pixel: leaving the fitted image (or the
    // letterbox) must not disable the arrow-key/Enter path.
    const pixel = pixelAt(event.clientX, event.clientY);
    if (pixel) cursor = pixel;
  }

  function onClick(event: MouseEvent) {
    event.preventDefault();
    event.stopPropagation();
    const pixel = pixelAt(event.clientX, event.clientY);
    if (!pixel) return;
    if (event.shiftKey) addPoint(pixel);
    else pick(pixel);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
      return;
    }
    if (status !== "ready" || !cursor) return;

    const step = event.shiftKey ? 10 : 1;
    let next: { x: number; y: number } | null = null;
    switch (event.key) {
      case "ArrowLeft":
        next = { x: Math.max(0, cursor.x - step), y: cursor.y };
        break;
      case "ArrowRight":
        next = { x: Math.min(imageWidth - 1, cursor.x + step), y: cursor.y };
        break;
      case "ArrowUp":
        next = { x: cursor.x, y: Math.max(0, cursor.y - step) };
        break;
      case "ArrowDown":
        next = { x: cursor.x, y: Math.min(imageHeight - 1, cursor.y + step) };
        break;
      case "Home":
        next = { x: 0, y: cursor.y };
        break;
      case "End":
        next = { x: imageWidth - 1, y: cursor.y };
        break;
      case "Backspace":
      case "Delete":
        if (points.length > 0) {
          event.preventDefault();
          points = points.slice(0, -1);
        }
        return;
      case "Enter":
      case " ":
        event.preventDefault();
        if (event.shiftKey) addPoint(cursor);
        else pick(cursor);
        return;
    }
    if (next) {
      event.preventDefault();
      cursor = next;
    }
  }
</script>

<div
  class="border-border-strong bg-background/95 pointer-events-auto absolute top-2 left-1/2 z-40 flex w-max max-w-[min(94%,38rem)] -translate-x-1/2 flex-col gap-2 rounded-lg border px-3 py-2 shadow-xl"
>
  <div class="flex items-center gap-2">
    <span
      class="bg-surface text-foreground-muted flex size-6 shrink-0 items-center justify-center rounded-md"
    >
      <Pipette class="h-3.5 w-3.5" />
    </span>
    <p class="min-w-0 flex-1 text-sm font-semibold">Kliknij na zrzucie: {target}</p>
    <button
      type="button"
      class="text-foreground-muted hover:bg-muted/70 hover:text-foreground focus-visible:ring-ring/60 inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium outline-none transition-colors focus-visible:ring-2"
      onclick={onCancel}
    >
      <X class="h-3.5 w-3.5" />
      Anuluj (Esc)
    </button>
  </div>

  <p
    id={helpId}
    class="text-xs leading-snug {status === 'error' ? 'text-destructive' : 'text-foreground-muted'}"
    role={status === "error" ? "alert" : "status"}
    aria-live="polite"
  >
    {#if status === "loading"}
      <Loader2 class="mr-1 inline h-3 w-3 animate-spin" />
      Wczytywanie zrzutu…
    {:else if status === "error"}
      {errorMessage}
    {:else}
      Shift+klik dodaje kolejne punkty. Z klawiatury: strzałki i Enter.
    {/if}
  </p>

  {#if status === "ready" && cursor}
    <div class="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <div class="flex items-center gap-2" data-testid="sampler-hover-color">
        <span
          class="border-border-strong size-7 shrink-0 rounded border"
          style="background-color: {hoverColor ? rgbCss(hoverColor) : 'transparent'}"
          aria-hidden="true"
        ></span>
        <div class="flex flex-col leading-tight">
          <span class="text-foreground-muted text-xs">Pod kursorem</span>
          <span class="font-mono text-xs font-semibold tabular-nums">
            {hoverColor ? formatRgb(hoverColor) : "—"}
          </span>
        </div>
      </div>
      {#if currentColor}
        <div class="flex items-center gap-2" data-testid="sampler-current-color">
          <span
            class="border-border-strong size-5 shrink-0 rounded border"
            style="background-color: {rgbCss(currentColor)}"
            aria-hidden="true"
          ></span>
          <div class="flex flex-col leading-tight">
            <span class="text-foreground-muted text-xs">Obecny</span>
            <span class="text-foreground-muted font-mono text-xs tabular-nums">
              {formatRgb(currentColor)}
            </span>
          </div>
        </div>
      {/if}
      <p class="text-foreground-muted font-mono text-xs" aria-hidden="true">
        x {cursor.x} · y {cursor.y} px
      </p>
    </div>

    <div class="flex flex-wrap items-center gap-x-3 gap-y-1.5">
      <div class="flex items-center gap-1" role="group" aria-label="Rozmiar próbki">
        <span class="text-foreground-muted mr-0.5 text-xs">Próbka</span>
        {#each SAMPLE_SIZES as size (size)}
          <button
            type="button"
            class="focus-visible:ring-ring/60 min-h-6 rounded-md border px-2 py-0.5 text-xs outline-none transition-colors focus-visible:ring-2 {sampleSize ===
            size
              ? 'border-accent bg-accent-soft text-foreground'
              : 'border-border text-foreground-muted hover:text-foreground'}"
            aria-pressed={sampleSize === size}
            title={size === 1 ? "Dokładny piksel" : `Mediana z obszaru ${SIZE_LABEL[size]} px`}
            onclick={() => setSampleSize(size)}
          >
            {SIZE_LABEL[size]}
          </button>
        {/each}
      </div>
      {#if roiPx}
        <button
          type="button"
          class="focus-visible:ring-ring/60 min-h-6 rounded-md border px-2 py-0.5 text-xs outline-none transition-colors focus-visible:ring-2 {showMatches
            ? 'border-accent bg-accent-soft text-foreground'
            : 'border-border text-foreground-muted hover:text-foreground'}"
          aria-pressed={showMatches}
          onclick={toggleMatches}
        >
          Podświetl dopasowanie
        </button>
        {#if showMatches && matchPercent !== null}
          <span class="text-foreground-muted text-xs tabular-nums">
            pasuje {matchPercent}% obszaru · {previewSignal ? describeTolerance(previewSignal) : ""}
          </span>
        {/if}
      {/if}
    </div>

    {#if points.length > 0 && pointsResult}
      <div
        class="border-border flex flex-wrap items-center gap-2 border-t pt-2"
        data-testid="sampler-points"
      >
        <span class="text-foreground-muted text-xs">Punkty ({points.length})</span>
        <span class="flex flex-wrap gap-0.5" aria-hidden="true">
          {#each points as point, idx (idx)}
            <span
              class="border-border-strong size-3.5 rounded-[2px] border"
              style="background-color: {rgbCss(point.color)}"
              title={formatRgb(point.color)}
            ></span>
          {/each}
        </span>
        <span class="font-mono text-xs tabular-nums">
          → {formatRgb(pointsResult.color)}{pointsResult.fit === null || !previewSignal
            ? ""
            : ` · ${describeTolerance(previewSignal)}`}
        </span>
        <span class="ml-auto flex gap-1">
          <button
            type="button"
            class="text-foreground-muted hover:bg-muted/70 hover:text-foreground focus-visible:ring-ring/60 rounded-md px-2 py-0.5 text-xs outline-none focus-visible:ring-2"
            onclick={clearPoints}
          >
            Wyczyść
          </button>
          <button
            type="button"
            class="bg-primary-action hover:bg-primary-action-hover text-primary-foreground focus-visible:ring-ring/60 rounded-md px-2 py-0.5 text-xs font-medium outline-none focus-visible:ring-2"
            onclick={applyPoints}
          >
            Zastosuj punkty
          </button>
        </span>
      </div>
    {/if}
  {/if}
</div>

<div
  bind:this={surfaceEl}
  class="focus-visible:outline-accent absolute z-30 touch-none outline-none select-none focus-visible:outline-2 focus-visible:outline-offset-[-2px] {status ===
  'ready'
    ? 'cursor-crosshair'
    : 'cursor-default'}"
  style="left: {fit.left}px; top: {fit.top}px; width: {fit.width}px; height: {fit.height}px"
  tabindex="0"
  role="button"
  aria-label="Pobieranie koloru ze zrzutu: {target}"
  aria-describedby={helpId}
  aria-busy={status === "loading"}
  aria-disabled={status !== "ready"}
  onmousemove={onMouseMove}
  onclick={onClick}
  onkeydown={onKeydown}
  onpointerdown={(event) => {
    event.preventDefault();
    surfaceEl?.focus();
  }}
>
  {#if status === "ready" && roiPx}
    {#if showMatches && frame && previewSignal}
      <MatchOverlay
        {frame}
        rect={roiPx}
        signal={previewSignal}
        bind:ratio={matchRatio}
        testId="sampler-match-overlay"
      />
    {:else}
      <div
        class="pointer-events-none absolute border border-dashed border-white/70 shadow-[0_0_0_1px_rgb(0_0_0_/_0.6)]"
        style={roiStyle}
      ></div>
    {/if}
  {/if}

  {#if status === "ready"}
    {#each points as point, idx (idx)}
      <span
        class="pointer-events-none absolute z-10 size-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-[0_0_0_1px_rgb(0_0_0_/_0.85)]"
        style="{percentStyle(point.x, point.y)}; background-color: {rgbCss(point.color)}"
      ></span>
    {/each}
  {/if}

  {#if status === "ready" && cursor}
    <div
      class="pointer-events-none absolute z-10 size-5 -translate-x-1/2 -translate-y-1/2"
      style={markerStyle}
    >
      <span
        class="border-background absolute inset-0 rounded-full border-2 bg-white/20 shadow-[0_0_0_1px_rgb(0_0_0_/_0.85)]"
      ></span>
      <span
        class="bg-background absolute top-1/2 left-1/2 h-1.5 w-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full shadow-[0_0_0_1px_rgb(255_255_255_/_0.9)]"
      ></span>
      <span
        class="bg-background absolute top-1/2 left-1/2 h-px w-7 -translate-x-1/2 -translate-y-1/2 shadow-[0_0_0_1px_rgb(255_255_255_/_0.7)]"
      ></span>
      <span
        class="bg-background absolute top-1/2 left-1/2 h-7 w-px -translate-x-1/2 -translate-y-1/2 shadow-[0_0_0_1px_rgb(255_255_255_/_0.7)]"
      ></span>
    </div>

    {#if loupe}
      <div
        class="border-border-strong bg-background pointer-events-none absolute z-20 overflow-hidden rounded-md border-2 shadow-xl"
        style={loupeStyle}
        data-testid="sampler-loupe"
        aria-hidden="true"
      >
        <div
          class="relative grid"
          style="grid-template-columns: repeat({LOUPE_SIDE}, {LOUPE_CELL_PX}px); grid-auto-rows: {LOUPE_CELL_PX}px"
        >
          {#each loupe as cell, idx (idx)}
            <span
              style="background-color: {cell
                ? rgbCss(cell)
                : 'transparent'}; background-image: {cell
                ? 'none'
                : 'repeating-linear-gradient(45deg, rgb(0 0 0 / 0.25) 0 2px, transparent 2px 4px)'}"
            ></span>
          {/each}
          <span
            class="absolute border border-white shadow-[0_0_0_1px_rgb(0_0_0_/_0.9)]"
            style="left: {(LOUPE_RADIUS - Math.floor(sampleSize / 2)) *
              LOUPE_CELL_PX}px; top: {(LOUPE_RADIUS - Math.floor(sampleSize / 2)) *
              LOUPE_CELL_PX}px; width: {sampleSize * LOUPE_CELL_PX}px; height: {sampleSize *
              LOUPE_CELL_PX}px"
          ></span>
        </div>
        {#if hoverColor}
          <div
            class="border-border-strong flex items-center gap-1.5 border-t px-1.5 py-1"
            style="width: {LOUPE_SIDE * LOUPE_CELL_PX}px"
          >
            <span
              class="border-border-strong size-3 shrink-0 rounded-[2px] border"
              style="background-color: {rgbCss(hoverColor)}"
            ></span>
            <span class="font-mono text-xs tabular-nums">{formatRgb(hoverColor)}</span>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>
