<script lang="ts">
  import { paintSignalMask, type MaskEvaluation } from "./signal-mask";
  import { createPainter, imageContext, paintKey } from "./paint-schedule";
  import type { FrameBuffer } from "./pixel-sampling";
  import type { PixelRect } from "./roi-geometry";
  import type { SubtitleDetectionConfig } from "#lib/bindings.ts";

  type Props = {
    frame: FrameBuffer;
    /** The ROI in source pixels, already clamped inside the frame. */
    rect: PixelRect;
    config: SubtitleDetectionConfig;
    /** The mask's counts and verdict on this frame; written after each paint. */
    evaluation?: MaskEvaluation | null;
  };

  let { frame, rect, config, evaluation = $bindable(null) }: Props = $props();

  let canvasEl = $state<HTMLCanvasElement | null>(null);

  const boxStyle = $derived(
    `left: ${(rect.x / frame.width) * 100}%; top: ${(rect.y / frame.height) * 100}%; ` +
      `width: ${(rect.width / frame.width) * 100}%; height: ${(rect.height / frame.height) * 100}%`,
  );

  const painter = createPainter();
  $effect(() => {
    const source = frame;
    const area = rect;
    // Snapshot reads every nested field, so any colour/tolerance edit repaints.
    const cfg = $state.snapshot(config) as SubtitleDetectionConfig;
    const canvas = canvasEl;
    if (!canvas) return;
    return painter.request([canvas, source], paintKey(area, cfg), () => {
      const context = imageContext(canvas);
      if (!context) return;
      const image = context.createImageData(area.width, area.height);
      evaluation = paintSignalMask(cfg, source, area, image.data);
      context.putImageData(image, 0, 0);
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
    data-testid="signal-mask-overlay"
  ></canvas>
</div>
