<script lang="ts">
  import { onDestroy } from "svelte";
  import { CanvasZoom, HANDLE_ROOM } from "./canvas-zoom.svelte";
  import { describeTolerance } from "./color-model";
  import type { SignalFit } from "./signal-fit";
  import ImageOff from "@lucide/svelte/icons/image-off";
  import {
    fitContain,
    mapSpecToFramePx,
    stretchGeometry,
    type FitRect,
    type PixelRect,
  } from "./roi-geometry";
  import RoiOverlay from "./roi-overlay.svelte";
  import BeforeAfterSlider from "./before-after-slider.svelte";
  import SignalSampler from "./signal-sampler.svelte";
  import MatchOverlay from "./match-overlay.svelte";
  import SignalMaskOverlay from "./signal-mask-overlay.svelte";
  import { formatShare } from "./signal-detection-model";
  import type { MaskEvaluation } from "./signal-mask";
  import { loadFrameBuffer } from "./frame-buffer";
  import { clampPixelRect, type FrameBuffer } from "./pixel-sampling";
  import type { RoiPreset, RoiRect, SubtitleDetectionConfig } from "#lib/bindings.ts";
  import type { MatchPreview, SignalSamplingTarget } from "./preset-editor-state.svelte";
  import type { Rgb } from "./signal-color";

  export type CanvasMode = "roi" | "preprocessing";

  type Props = {
    imageBase64: string | null;
    imageWidth: number;
    imageHeight: number;
    rois: RoiPreset[];
    activeRoiIdx: number;
    beforeAfter: { before: string; after: string } | null;
    mode: CanvasMode;
    onRoiRectChange: (idx: number, rect: RoiRect) => void;
    onSelectRoi?: (idx: number) => void;
    /** The active area is a placeholder: a drag over it draws the real one. */
    drawInside?: boolean;
    showBands?: boolean;
    zoom?: CanvasZoom;
    sampling?: SignalSamplingTarget | null;
    onSignalSample?: (token: number, color: Rgb, fit: SignalFit | null) => void;
    onCancelSignalSampling?: () => void;
    /** Tolerance being adjusted: its matches are highlighted on the frame. */
    matchPreview?: MatchPreview | null;
    /** The active ROI's mask, painted over the frame while set. */
    signalMask?: SubtitleDetectionConfig | null;
  };

  let {
    imageBase64,
    imageWidth,
    imageHeight,
    rois,
    activeRoiIdx,
    beforeAfter,
    mode,
    onRoiRectChange,
    onSelectRoi = () => {},
    drawInside = false,
    showBands = true,
    zoom = new CanvasZoom(),
    sampling = null,
    onSignalSample = () => {},
    onCancelSignalSampling = () => {},
    matchPreview = null,
    signalMask = null,
  }: Props = $props();

  let containerEl = $state<HTMLElement | null>(null);
  let containerW = $state(0);
  let containerH = $state(0);

  const base = $derived.by<FitRect | null>(() => {
    const inner = fitContain(
      Math.max(0, containerW - 2 * HANDLE_ROOM),
      Math.max(0, containerH - 2 * HANDLE_ROOM),
      imageWidth,
      imageHeight,
    );
    return inner && { ...inner, left: inner.left + HANDLE_ROOM, top: inner.top + HANDLE_ROOM };
  });
  const size = $derived({ width: containerW, height: containerH });
  const fit = $derived(base && zoom.place(base, size));
  $effect(() => zoom.measure(base, size));
  // Single source pixels stay sharp up close, which is when a colour is picked.
  const pixelated = $derived(fit !== null && fit.width > 2 * imageWidth);

  function onWheel(event: WheelEvent) {
    if (!containerEl) return;
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      const box = containerEl.getBoundingClientRect();
      zoom.zoomAt(
        { x: event.clientX - box.left, y: event.clientY - box.top },
        Math.exp(-event.deltaY * 0.002),
      );
    } else if (zoom.zoomed) {
      event.preventDefault();
      if (event.shiftKey && event.deltaX === 0) zoom.pan(-event.deltaY, 0);
      else zoom.pan(-event.deltaX, -event.deltaY);
    }
  }

  // The middle button pans in every view, also while a colour is picked.
  let panFrom: { x: number; y: number } | null = null;

  function startPan(event: PointerEvent) {
    if (event.button !== 1 || !zoom.zoomed) return;
    event.preventDefault();
    event.stopPropagation();
    panFrom = { x: event.clientX, y: event.clientY };
    window.addEventListener("pointermove", onPan);
    window.addEventListener("pointerup", endPan);
    window.addEventListener("pointercancel", endPan);
  }

  function onPan(event: PointerEvent) {
    if (!panFrom) return;
    zoom.pan(event.clientX - panFrom.x, event.clientY - panFrom.y);
    panFrom = { x: event.clientX, y: event.clientY };
  }

  function endPan() {
    panFrom = null;
    window.removeEventListener("pointermove", onPan);
    window.removeEventListener("pointerup", endPan);
    window.removeEventListener("pointercancel", endPan);
  }

  onDestroy(endPan);

  const src = $derived(imageBase64 ? `data:image/png;base64,${imageBase64}` : null);
  const activeRect = $derived(rois[activeRoiIdx]?.rect ?? null);
  function roiPixels(roiIdx: number): PixelRect | null {
    const roi = rois[roiIdx];
    if (!roi) return null;
    return mapSpecToFramePx(roi.rect, roi.geometry ?? stretchGeometry(), imageWidth, imageHeight);
  }

  // The sampled ROI in source pixels, so the sampler can limit its live match
  // highlight to the region the mask actually scans.
  const samplingRoiPx = $derived(sampling ? roiPixels(sampling.roiIdx) : null);

  // Tolerance highlight outside sampling. The sampler owns its own decoded
  // copy, so this one only runs while no sampling session is open.
  const previewActive = $derived(
    matchPreview !== null && sampling === null && matchPreview.roiIdx === activeRoiIdx,
  );
  const previewRect = $derived(
    previewActive && matchPreview
      ? (() => {
          const px = roiPixels(matchPreview.roiIdx);
          return px ? clampPixelRect(px, imageWidth, imageHeight) : null;
        })()
      : null,
  );
  // The full mask yields to sampling and to a tolerance highlight, which are
  // more specific to what the author is doing right now.
  const maskActive = $derived(signalMask !== null && sampling === null && !previewActive);
  const maskRect = $derived.by(() => {
    if (!maskActive) return null;
    const px = roiPixels(activeRoiIdx);
    return px ? clampPixelRect(px, imageWidth, imageHeight) : null;
  });
  let maskEvaluation = $state<MaskEvaluation | null>(null);
  const maskSummary = $derived.by(() => {
    const e = maskEvaluation;
    if (!e || e.total === 0) return null;
    const verdict = e.verdict.kind === "pass" ? "przechodzi" : "pominięty";
    return `Maska: pasuje ${formatShare(e.union / e.total, 1)} obszaru · zrzut ${verdict}`;
  });

  let previewFrame = $state.raw<FrameBuffer | null>(null);
  let previewRatio = $state<number | null>(null);
  const previewPercent = $derived(
    previewRatio === null
      ? null
      : (previewRatio * 100).toLocaleString("pl-PL", { maximumFractionDigits: 1 }),
  );

  $effect(() => {
    if ((!previewActive && !maskActive) || !src) {
      previewFrame = null;
      previewRatio = null;
      maskEvaluation = null;
      return;
    }
    let cancelled = false;
    void loadFrameBuffer(src, imageWidth, imageHeight).then((frame) => {
      if (!cancelled) previewFrame = frame;
    });
    return () => {
      cancelled = true;
    };
  });
  // Sampling owns the pointer and the raw source. ROI drawing/resizing and
  // the compare slider both step aside so they cannot intercept the pick.
  const showOverlay = $derived(mode === "roi" && sampling === null);
  const showSlider = $derived(
    mode === "preprocessing" && beforeAfter !== null && sampling === null,
  );
</script>

<div
  class="relative isolate h-full min-h-0 w-full min-w-0 flex-1 overflow-hidden"
  bind:this={containerEl}
  bind:clientWidth={containerW}
  bind:clientHeight={containerH}
  onwheel={onWheel}
  onpointerdowncapture={startPan}
  role="presentation"
>
  {#if src && fit}
    <img
      {src}
      alt="Podgląd"
      class="pointer-events-none absolute max-w-none rounded object-contain"
      style="left: {fit.left}px; top: {fit.top}px; width: {fit.width}px; height: {fit.height}px;"
      style:image-rendering={pixelated ? "pixelated" : null}
      draggable="false"
    />

    {#if sampling}
      <SignalSampler
        token={sampling.token}
        imageSrc={src}
        {imageWidth}
        {imageHeight}
        {fit}
        {containerEl}
        {containerW}
        {containerH}
        target={sampling.label}
        currentColor={sampling.append ? null : sampling.expectedColor}
        currentSignal={sampling.expectedSignal}
        roiRect={samplingRoiPx}
        onSample={onSignalSample}
        onCancel={onCancelSignalSampling}
      />
    {/if}

    {#if showOverlay}
      <RoiOverlay
        {rois}
        {activeRoiIdx}
        {fit}
        {containerEl}
        {containerW}
        {containerH}
        frameWidth={imageWidth}
        frameHeight={imageHeight}
        {onRoiRectChange}
        {onSelectRoi}
        {drawInside}
        {showBands}
      />
    {/if}

    {#if previewActive && matchPreview && previewFrame && previewRect}
      <div
        class="pointer-events-none absolute z-20"
        style="left: {fit.left}px; top: {fit.top}px; width: {fit.width}px; height: {fit.height}px"
      >
        <MatchOverlay
          frame={previewFrame}
          rect={previewRect}
          signal={matchPreview.signal}
          bind:ratio={previewRatio}
          testId="tolerance-match-overlay"
        />
      </div>
      {#if previewPercent !== null}
        <p
          class="border-border-strong bg-background/95 pointer-events-none absolute top-2 left-1/2 z-30 max-w-[calc(100%-1rem)] -translate-x-1/2 rounded-md border px-2 py-1 text-xs tabular-nums shadow"
          role="status"
        >
          Podgląd dopasowania: pasuje {previewPercent}% obszaru · {describeTolerance(
            matchPreview.signal,
          )}
        </p>
      {/if}
    {/if}

    {#if maskActive && signalMask && previewFrame && maskRect}
      <div
        class="pointer-events-none absolute z-20"
        style="left: {fit.left}px; top: {fit.top}px; width: {fit.width}px; height: {fit.height}px"
      >
        <SignalMaskOverlay
          frame={previewFrame}
          rect={maskRect}
          config={signalMask}
          bind:evaluation={maskEvaluation}
        />
      </div>
      {#if maskSummary}
        <p
          class="border-border-strong bg-background/95 pointer-events-none absolute top-2 left-1/2 z-30 max-w-[calc(100%-1rem)] -translate-x-1/2 rounded-md border px-2 py-1 text-xs tabular-nums shadow"
          role="status"
        >
          {maskSummary}
        </p>
      {/if}
    {/if}

    {#if showSlider && beforeAfter}
      <BeforeAfterSlider
        {activeRect}
        {fit}
        {containerEl}
        beforePng={beforeAfter.before}
        afterPng={beforeAfter.after}
      />
    {/if}
  {:else}
    <div
      class="text-foreground-muted absolute inset-0 flex h-full w-full flex-col items-center justify-center gap-2 text-center text-sm"
    >
      <div class="bg-surface rounded-full border border-border p-3">
        <ImageOff class="h-5 w-5 opacity-60" />
      </div>
      <div>
        <p class="text-sm font-medium text-foreground">Brak obrazu</p>
        <p class="text-xs">Wczytaj zrzut z gry, aby rozpocząć edycję.</p>
      </div>
    </div>
  {/if}
</div>
