<script lang="ts">
  import { cn } from "#lib/utils.ts";

  type Props = {
    /** Rendered edge length in pixels. */
    size?: number;
    class?: string;
  };

  let { size = 20, class: className = "" }: Props = $props();
</script>

<!--
  The GameReader mark: the brand logo (transparent, taller than wide, drawn
  with object-contain in a square box; `static/brand-mark.svg`). The
  same artwork is the window/tray/installer icon (`resources/png/icon.ico`)
  and the favicon.
-->
<img
  src="/brand-mark.svg"
  alt="GameReader"
  width={size}
  height={size}
  draggable="false"
  class={cn("shrink-0 select-none object-contain", className)}
/>
