<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import type { RoiRect } from "#lib/bindings.ts";
  import { clamp01, type FitRect } from "./roi-geometry";

  type Props = {
    activeRect: RoiRect | null;
    fit: FitRect | null;
    beforePng: string;
    afterPng: string;
    /** The canvas container — needed to map viewport clientX → local px. */
    containerEl: HTMLElement | null;
  };

  let { activeRect, fit, beforePng, afterPng, containerEl }: Props = $props();

  /** The middle of the visible part: a zoomed picture is larger than the canvas. */
  function visibleMiddle(start: number, length: number, room: number | undefined): number {
    const end = Math.min(start + length, room || Infinity);
    return (Math.max(start, 0) + end) / 2;
  }

  // The divider starts where the author is looking.
  let sliderPos = $state(
    untrack(() =>
      fit
        ? clamp01(
            (visibleMiddle(fit.left, fit.width, containerEl?.clientWidth) - fit.left) / fit.width,
          )
        : 0.5,
    ),
  );

  // Map a viewport clientX to a normalized split position within `fit`.
  function setFromClientX(clientX: number) {
    if (!fit || !containerEl) return;
    const localX = clientX - containerEl.getBoundingClientRect().left;
    const clampedX = Math.max(fit.left, Math.min(fit.left + fit.width, localX));
    sliderPos = clamp01((clampedX - fit.left) / fit.width);
  }

  function onPointerDown(evt: PointerEvent) {
    if (evt.button !== 0) return;
    evt.stopPropagation();
    setFromClientX(evt.clientX);
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", stop);
    window.addEventListener("pointercancel", stop);
  }

  function onPointerMove(evt: PointerEvent) {
    setFromClientX(evt.clientX);
  }

  function stop() {
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", stop);
    window.removeEventListener("pointercancel", stop);
  }

  function onKeydown(evt: KeyboardEvent) {
    const targets: Record<string, number> = {
      ArrowLeft: sliderPos - 0.05,
      ArrowDown: sliderPos - 0.05,
      ArrowRight: sliderPos + 0.05,
      ArrowUp: sliderPos + 0.05,
      Home: 0,
      End: 1,
    };
    if (!(evt.key in targets)) return;
    evt.preventDefault();
    sliderPos = clamp01(targets[evt.key]);
  }

  onDestroy(stop);

  const HANDLE_SIZE = 28;

  const splitX = $derived(fit ? fit.left + fit.width * sliderPos : 0);

  const areaStyle = $derived.by(() => {
    if (!fit) return "display:none";
    return `left:${fit.left}px;top:${fit.top}px;width:${fit.width}px;height:${fit.height}px`;
  });

  // Both pictures sit exactly on the screenshot; each shows its own side.
  const beforeClipStyle = $derived(`${areaStyle};clip-path:inset(0 ${(1 - sliderPos) * 100}% 0 0)`);
  const afterClipStyle = $derived(`${areaStyle};clip-path:inset(0 0 0 ${sliderPos * 100}%)`);

  const lineStyle = $derived.by(() => {
    if (!fit) return "display:none";
    return `left:${splitX}px;top:${fit.top}px;height:${fit.height}px`;
  });

  const handleStyle = $derived.by(() => {
    if (!fit) return "display:none";
    const middle = visibleMiddle(fit.top, fit.height, containerEl?.clientHeight);
    return `left:${splitX - HANDLE_SIZE / 2}px;top:${middle - HANDLE_SIZE / 2}px;width:${HANDLE_SIZE}px;height:${HANDLE_SIZE}px`;
  });

  const beforeLabelStyle = $derived.by(() => {
    if (!fit) return "display:none";
    return `left:${Math.max(fit.left, 0) + 8}px;top:${Math.max(fit.top, 0) + 8}px`;
  });

  const afterLabelStyle = $derived.by(() => {
    if (!fit) return "display:none";
    // A zoomed picture ends outside the canvas; the label stays in view.
    const right = Math.min(fit.left + fit.width, containerEl?.clientWidth || Infinity);
    return `left:${right - 44}px;top:${Math.max(fit.top, 0) + 8}px`;
  });
</script>

{#if activeRect && fit}
  <img
    src="data:image/png;base64,{beforePng}"
    alt="Przed"
    class="pointer-events-none absolute z-5 max-w-none"
    style={beforeClipStyle}
    draggable="false"
  />
  <img
    src="data:image/png;base64,{afterPng}"
    alt="Po"
    class="pointer-events-none absolute z-6 max-w-none"
    style={afterClipStyle}
    draggable="false"
  />

  <!-- Full-image capture layer: click / drag anywhere to move the divider. -->
  <div
    class="focus-visible:ring-ring absolute z-10 cursor-ew-resize touch-none rounded outline-none focus-visible:ring-2"
    style={areaStyle}
    role="slider"
    tabindex="0"
    aria-label="Porównanie przed obróbką i po niej"
    aria-valuemin={0}
    aria-valuemax={100}
    aria-valuenow={Math.round(sliderPos * 100)}
    onpointerdown={onPointerDown}
    onkeydown={onKeydown}
  ></div>

  <div class="bg-primary/90 pointer-events-none absolute z-11 w-0.5" style={lineStyle}></div>

  <div
    class="border-primary pointer-events-none absolute z-20 flex items-center justify-center rounded-full border-2 bg-white shadow-md"
    style={handleStyle}
  >
    <div class="flex gap-0.5">
      <div class="bg-primary h-3 w-0.5 rounded-full"></div>
      <div class="bg-primary h-3 w-0.5 rounded-full"></div>
    </div>
  </div>

  <div
    class="pointer-events-none absolute z-11 rounded bg-black/60 px-1.5 py-0.5 text-xs text-white"
    style={beforeLabelStyle}
  >
    Przed
  </div>
  <div
    class="pointer-events-none absolute z-11 rounded bg-black/60 px-1.5 py-0.5 text-xs text-white"
    style={afterLabelStyle}
  >
    Po
  </div>
{/if}
