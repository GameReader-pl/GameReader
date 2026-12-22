<script lang="ts">
  import { paintMatchMask, type FrameBuffer } from "./pixel-sampling";
  import { createPainter, imageContext, paintKey } from "./paint-schedule";
  import type { PixelRect } from "./roi-geometry";
  import type { SubtitleSignal } from "#lib/bindings.ts";

  type Props = {
    frame: FrameBuffer;
    /** The ROI in source pixels, already clamped inside the frame. */
    rect: PixelRect;
    /** The signal whose matching pixels are highlighted (model + outline). */
    signal: SubtitleSignal;
    /** Share of ROI pixels that match; written after each paint. */
    ratio?: number | null;
    testId?: string;
  };

  let { frame, rect, signal, ratio = $bindable(null), testId = "match-overlay" }: Props = $props();

  // Magenta reads against the usual white/yellow/red subtitle colours.
  const HIGHLIGHT = [255, 0, 255, 170] as const;

  let canvasEl = $state<HTMLCanvasElement | null>(null);

  const boxStyle = $derived(
    `left: ${(rect.x / frame.width) * 100}%; top: ${(rect.y / frame.height) * 100}%; ` +
      `width: ${(rect.width / frame.width) * 100}%; height: ${(rect.height / frame.height) * 100}%`,
  );

  // Pointer moves and slider drags change the signal far more often than the
  // eye can follow; the painter skips unchanged inputs and spaces repaints.
  const painter = createPainter();
  $effect(() => {
    const source = frame;
    const area = rect;
    const target = $state.snapshot(signal) as SubtitleSignal;
    const canvas = canvasEl;
    if (!canvas) return;
    // A new canvas element starts blank, so it is part of the identity too.
    return painter.request([canvas, source], paintKey(area, target), () => {
      const context = imageContext(canvas);
      if (!context) return;
      const image = context.createImageData(area.width, area.height);
      const matched = paintMatchMask(source, area, target, image.data, HIGHLIGHT);
      context.putImageData(image, 0, 0);
      ratio = matched / (area.width * area.height);
    });
  });
</script>

<div
  class="pointer-events-none absolute border border-dashed border-white/70 shadow-[0_0_0_1px_rgb(0_0_0_/_0.6)]"
  style={boxStyle}
>
  <canvas
    bind:this={canvasEl}
    width={rect.width}
    height={rect.height}
    class="absolute inset-0 h-full w-full [image-rendering:pixelated]"
    data-testid={testId}
  ></canvas>
</div>
