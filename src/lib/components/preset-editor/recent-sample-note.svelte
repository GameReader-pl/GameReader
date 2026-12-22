<script lang="ts">
  import { formatRgb, rgbCss } from "./signal-color";
  import type { RecentSample } from "./preset-editor-state.svelte";

  let { sample }: { sample: RecentSample } = $props();
</script>

<p class="text-foreground flex items-center gap-1.5 text-xs" role="status">
  <span
    class="border-border-strong size-3 shrink-0 rounded-[2px] border"
    style="background-color: {rgbCss(sample.color)}"
    aria-hidden="true"
  ></span>
  Pobrano ze zrzutu: <span class="font-mono tabular-nums">{formatRgb(sample.color)}</span>
  · tolerancja {sample.tolerance}
</p>
