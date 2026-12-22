<script lang="ts">
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";

  type Props = WithElementRef<HTMLAttributes<HTMLHRElement>> & {
    orientation?: "horizontal" | "vertical";
  };

  let {
    class: className,
    orientation = "horizontal",
    ref = $bindable(null),
    ...restProps
  }: Props = $props();
</script>

<hr
  bind:this={ref}
  data-orientation={orientation}
  class={cn(
    "border-border-strong shrink-0",
    orientation === "horizontal"
      ? "h-px w-full border-t border-l-0 border-r-0 border-b-0"
      : "h-full w-px border-l border-t-0 border-r-0 border-b-0",
    className,
  )}
  {...restProps}
/>
