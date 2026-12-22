<script lang="ts">
  import { onDestroy } from "svelte";
  import Move from "@lucide/svelte/icons/move";
  import type { RoiPreset, RoiRect } from "#lib/bindings.ts";
  import {
    canvasClientToImagePx,
    clamp01,
    cornerToScreen,
    isAnchored,
    mapSpecToFrameNormalized,
    pixelToNormalized,
    roiToScreen,
    type Corner,
    type FitRect,
  } from "./roi-geometry";

  type Props = {
    rois: RoiPreset[];
    activeRoiIdx: number;
    fit: FitRect | null;
    containerEl: HTMLElement | null;
    containerW: number;
    containerH: number;
    frameWidth: number;
    frameHeight: number;
    onRoiRectChange: (idx: number, rect: RoiRect) => void;
    onSelectRoi?: (idx: number) => void;
    /** The active area is a placeholder: a drag over it draws the real one. */
    drawInside?: boolean;
    /** The position filter's bands; noise while other settings are open. */
    showBands?: boolean;
  };

  let {
    rois,
    activeRoiIdx,
    fit,
    containerEl,
    containerW,
    containerH,
    frameWidth,
    frameHeight,
    onRoiRectChange,
    onSelectRoi = () => {},
    drawInside = false,
    showBands = true,
  }: Props = $props();

  const keysId = $props.id();

  const MIN_DRAW_PX = 6;
  /** A click that slips less than this does not move the area. */
  const MIN_MOVE_PX = 4;
  /** Arrow keys move by 1% of the screen, with Shift by 0.1%. */
  const KEY_STEP = 0.01;
  const FINE_KEY_STEP = 0.001;
  const MIN_SIZE = 0.01;

  const CORNERS: { id: Corner; name: string; cursor: string }[] = [
    { id: "tl", name: "lewy górny", cursor: "cursor-nwse-resize" },
    { id: "tr", name: "prawy górny", cursor: "cursor-nesw-resize" },
    { id: "bl", name: "lewy dolny", cursor: "cursor-nesw-resize" },
    { id: "br", name: "prawy dolny", cursor: "cursor-nwse-resize" },
  ];

  type Point = { x: number; y: number };
  type Box = { x: number; y: number; width: number; height: number };
  type Gesture =
    | { kind: "draw"; start: Point; current: Point }
    | { kind: "resize"; roiIdx: number; fixed: Point }
    | { kind: "move"; roiIdx: number; start: Point; from: Box; moved: boolean };

  let gesture = $state.raw<Gesture | null>(null);
  let pendingRect: RoiRect | null = null;
  let rafId = 0;

  /** The pointer in screen pixels of the fitted image. */
  function getPx(evt: MouseEvent): Point | null {
    if (!containerEl || !fit) return null;
    const rect = containerEl.getBoundingClientRect();
    return canvasClientToImagePx(evt.clientX, evt.clientY, rect, containerW, containerH, fit);
  }

  function isMapped(roi: RoiPreset): boolean {
    const geometry = roi.geometry;
    return (
      geometry !== undefined &&
      isAnchored(geometry) &&
      (geometry.reference.width !== frameWidth || geometry.reference.height !== frameHeight)
    );
  }

  function displayRect(roi: RoiPreset): RoiRect {
    return roi.geometry !== undefined && isMapped(roi)
      ? mapSpecToFrameNormalized(roi.rect, roi.geometry, frameWidth, frameHeight)
      : roi.rect;
  }

  function displayBox(roi: RoiPreset): Box {
    const r = displayRect(roi);
    return { x: r.x ?? 0, y: r.y ?? 0, width: r.width ?? 0, height: r.height ?? 0 };
  }

  function boxBetween(a: Point, b: Point): Box {
    return {
      x: Math.min(a.x, b.x),
      y: Math.min(a.y, b.y),
      width: Math.abs(a.x - b.x),
      height: Math.abs(a.y - b.y),
    };
  }

  function moved(box: Box, dx: number, dy: number): Box {
    return {
      ...box,
      x: Math.max(0, Math.min(1 - box.width, box.x + dx)),
      y: Math.max(0, Math.min(1 - box.height, box.y + dy)),
    };
  }

  function cornerPoint(box: Box, corner: Corner): Point {
    return {
      x: corner === "tl" || corner === "bl" ? box.x : box.x + box.width,
      y: corner === "tl" || corner === "tr" ? box.y : box.y + box.height,
    };
  }

  const OPPOSITE: Record<Corner, Corner> = { tl: "br", tr: "bl", bl: "tr", br: "tl" };

  function commitRect(idx: number, rect: RoiRect) {
    pendingRect = rect;
    if (rafId) cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(() => {
      if (pendingRect) onRoiRectChange(idx, pendingRect);
      pendingRect = null;
      rafId = 0;
    });
  }

  // The window follows every gesture, so leaving the screenshot does not end it.
  function begin(next: Gesture) {
    gesture = next;
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", endGesture);
  }

  function endGesture() {
    gesture = null;
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", onPointerUp);
    window.removeEventListener("pointercancel", endGesture);
  }

  function contains(box: Box, p: Point): boolean {
    return p.x > box.x && p.x < box.x + box.width && p.y > box.y && p.y < box.y + box.height;
  }

  /** The smallest area under the point, so one inside another can be reached. */
  function areaAt(p: Point): number | null {
    let found: { idx: number; size: number } | null = null;
    for (const [idx, roi] of rois.entries()) {
      const box = displayBox(roi);
      const size = box.width * box.height;
      if (contains(box, p) && (!found || size < found.size)) found = { idx, size };
    }
    return found?.idx ?? null;
  }

  // Inside an area the drag moves it; beside every area it draws the active one.
  function startOnCanvas(evt: PointerEvent) {
    if (gesture || evt.button !== 0) return;
    const p = getPx(evt);
    if (!p || !fit) return;
    const point = pixelToNormalized(p.x, p.y, fit);
    const active = rois[activeRoiIdx];
    const overActive = active !== undefined && contains(displayBox(active), point);
    const target = overActive ? activeRoiIdx : areaAt(point);
    if (target === null || (overActive && drawInside)) {
      if (active) begin({ kind: "draw", start: p, current: p });
      return;
    }
    if (target !== activeRoiIdx) onSelectRoi(target);
    begin({
      kind: "move",
      roiIdx: target,
      start: point,
      from: displayBox(rois[target]),
      moved: false,
    });
  }

  function startResize(evt: PointerEvent, corner: Corner, roiIdx: number) {
    evt.stopPropagation();
    if (evt.button !== 0) return;
    begin({
      kind: "resize",
      roiIdx,
      fixed: cornerPoint(displayBox(rois[roiIdx]), OPPOSITE[corner]),
    });
  }

  function startMove(evt: PointerEvent, roiIdx: number) {
    evt.stopPropagation();
    const p = getPx(evt);
    if (evt.button !== 0 || !p || !fit) return;
    begin({
      kind: "move",
      roiIdx,
      start: pixelToNormalized(p.x, p.y, fit),
      from: displayBox(rois[roiIdx]),
      moved: false,
    });
  }

  function onPointerMove(evt: PointerEvent) {
    const p = getPx(evt);
    if (!gesture || !p || !fit) return;
    if (gesture.kind === "draw") {
      gesture = { ...gesture, current: p };
      return;
    }
    const point = pixelToNormalized(p.x, p.y, fit);
    if (gesture.kind === "resize") {
      const box = boxBetween(point, gesture.fixed);
      // A frame folded to a line reads nothing and cannot be saved.
      if (box.width >= MIN_SIZE && box.height >= MIN_SIZE) commitRect(gesture.roiIdx, box);
    } else {
      const dx = point.x - gesture.start.x;
      const dy = point.y - gesture.start.y;
      if (!gesture.moved && Math.hypot(dx * fit.width, dy * fit.height) < MIN_MOVE_PX) return;
      gesture.moved = true;
      commitRect(gesture.roiIdx, moved(gesture.from, dx, dy));
    }
  }

  function onPointerUp() {
    const done = gesture;
    endGesture();
    if (done?.kind === "move" && !done.moved) {
      // A plain click reaches an area lying inside the active one.
      const clicked = areaAt(done.start);
      if (clicked !== null && clicked !== activeRoiIdx) onSelectRoi(clicked);
    }
    if (done?.kind !== "draw" || !fit) return;
    // A click with a shaky hand must not replace the area with a speck.
    if (
      Math.abs(done.current.x - done.start.x) < MIN_DRAW_PX ||
      Math.abs(done.current.y - done.start.y) < MIN_DRAW_PX
    ) {
      return;
    }
    const normalized = (p: Point): Point => ({
      x: clamp01(p.x / fit.width),
      y: clamp01(p.y / fit.height),
    });
    commitRect(activeRoiIdx, boxBetween(normalized(done.start), normalized(done.current)));
  }

  function arrowDelta(evt: KeyboardEvent): Point | null {
    const step = evt.shiftKey ? FINE_KEY_STEP : KEY_STEP;
    switch (evt.key) {
      case "ArrowLeft":
        return { x: -step, y: 0 };
      case "ArrowRight":
        return { x: step, y: 0 };
      case "ArrowUp":
        return { x: 0, y: -step };
      case "ArrowDown":
        return { x: 0, y: step };
      default:
        return null;
    }
  }

  function onMoveKey(evt: KeyboardEvent, roiIdx: number) {
    const delta = arrowDelta(evt);
    if (!delta) return;
    evt.preventDefault();
    onRoiRectChange(roiIdx, moved(displayBox(rois[roiIdx]), delta.x, delta.y));
  }

  function onCornerKey(evt: KeyboardEvent, corner: Corner, roiIdx: number) {
    const delta = arrowDelta(evt);
    if (!delta) return;
    evt.preventDefault();
    const box = displayBox(rois[roiIdx]);
    const from = cornerPoint(box, corner);
    const fixed = cornerPoint(box, OPPOSITE[corner]);
    // The corner stops before the opposite one instead of turning the frame over.
    const along = (value: number, change: number, stop: number) => {
      const next = clamp01(value + change);
      return value < stop ? Math.min(next, stop - MIN_SIZE) : Math.max(next, stop + MIN_SIZE);
    };
    const to = {
      x: delta.x === 0 ? from.x : along(from.x, delta.x, fixed.x),
      y: delta.y === 0 ? from.y : along(from.y, delta.y, fixed.y),
    };
    onRoiRectChange(roiIdx, boxBetween(to, fixed));
  }

  function roiBoxStyle(roi: RoiPreset): string {
    if (!fit) return "display:none";
    const box = roiToScreen(displayRect(roi), fit);
    return `left:${box.left}px;top:${box.top}px;width:${box.width}px;height:${box.height}px`;
  }

  /** Centred on the frame's top edge. */
  function gripStyle(roi: RoiPreset): string {
    if (!fit) return "display:none";
    const box = roiToScreen(displayRect(roi), fit);
    return `left:${box.left + box.width / 2}px;top:${Math.max(14, box.top)}px`;
  }

  function cornerBoxStyle(roi: RoiPreset, corner: Corner): string {
    if (!fit) return "display:none";
    const box = cornerToScreen(corner, displayRect(roi), fit);
    return `left:${box.left}px;top:${box.top}px`;
  }

  /**
   * Enabled bands of the active ROI, as screen-space strips inside its box.
   *
   * Bands are ratios of the OCR image width, and the runtime gate resolves
   * them against the *preprocessed* crop — so this preview matches the real
   * filter under any uniform horizontal scaling (`Resize`, `Scale`). A
   * `Rotate` step re-orients the image and would break the correspondence;
   * the overlay does not model that.
   */
  function bandStyles(roi: RoiPreset): string[] {
    if (!fit) return [];
    const bands = roi.center_line_filter?.bands ?? [];
    if (bands.length === 0) return [];
    const box = roiToScreen(displayRect(roi), fit);
    return bands
      .filter((b) => b.enabled !== false)
      .map((b) => {
        const left = box.left + box.width * (b.start_ratio ?? 0);
        const width = box.width * (b.width_ratio ?? 0);
        return `left:${left}px;top:${box.top}px;width:${width}px;height:${box.height}px`;
      });
  }

  const drawStyle = $derived.by(() => {
    if (gesture?.kind !== "draw" || !fit) return null;
    const box = boxBetween(gesture.start, gesture.current);
    return `left:${fit.left + box.x}px;top:${fit.top + box.y}px;width:${box.width}px;height:${box.height}px`;
  });

  onDestroy(() => {
    if (rafId) cancelAnimationFrame(rafId);
    endGesture();
  });
</script>

<div
  class="absolute inset-0 cursor-crosshair touch-none select-none"
  onpointerdown={startOnCanvas}
  role="presentation"
>
  {#each rois as roi, i (i)}
    {@const active = i === activeRoiIdx}
    <!-- The pointer is handled by the layer; the boxes only set the cursor. -->
    <div
      class="absolute border-2 {isMapped(roi) ? 'border-dashed' : 'border-solid'} {active
        ? `border-primary ${drawInside ? '' : 'cursor-move'}`
        : 'cursor-pointer border-white/70 hover:border-white'}"
      style={roiBoxStyle(roi)}
    >
      {#if rois.length > 1}
        <span
          class="pointer-events-none absolute top-0 left-0 max-w-full truncate px-1.5 py-0.5 text-xs {active
            ? 'bg-primary-action text-primary-foreground'
            : 'bg-black/75 text-white'}">{roi.name || `Obszar ${i + 1}`}</span
        >
      {/if}
    </div>
  {/each}

  {#if showBands && rois[activeRoiIdx]}
    {#each bandStyles(rois[activeRoiIdx]) as style, bIdx (bIdx)}
      <div
        class="pointer-events-none absolute border-x border-dashed border-primary bg-primary/15"
        {style}
      ></div>
    {/each}
  {/if}

  {#if fit && rois[activeRoiIdx]}
    {@const roi = rois[activeRoiIdx]}
    <button
      type="button"
      class="border-primary focus-visible:ring-ring absolute z-10 flex h-6 w-9 -translate-x-1/2 -translate-y-1/2 cursor-move touch-none items-center justify-center rounded-full border-2 bg-white text-black shadow outline-none focus-visible:ring-3"
      style={gripStyle(roi)}
      aria-label="Przesuń ramkę"
      aria-describedby={keysId}
      data-tooltip="Przesuń ramkę"
      onpointerdown={(e) => startMove(e, activeRoiIdx)}
      onkeydown={(e) => onMoveKey(e, activeRoiIdx)}
    >
      <Move class="size-3.5" aria-hidden="true" />
    </button>
    {#each CORNERS as corner (corner.id)}
      <button
        type="button"
        class="border-primary focus-visible:ring-ring absolute z-10 size-3.5 -translate-x-1/2 -translate-y-1/2 touch-none rounded-full border-2 bg-white shadow outline-none after:absolute after:-inset-2 focus-visible:ring-3 {corner.cursor}"
        style={cornerBoxStyle(roi, corner.id)}
        aria-label="Róg ramki: {corner.name}"
        aria-describedby={keysId}
        onpointerdown={(e) => startResize(e, corner.id, activeRoiIdx)}
        onkeydown={(e) => onCornerKey(e, corner.id, activeRoiIdx)}
      ></button>
    {/each}
    <span id={keysId} class="sr-only">Strzałki zmieniają o 1%, z klawiszem Shift o 0,1%.</span>
  {/if}

  {#if drawStyle}
    <div
      class="border-primary pointer-events-none absolute border-2 border-dashed"
      style={drawStyle}
    ></div>
  {/if}
</div>
