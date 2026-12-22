<script lang="ts">
  import { getTooltipContext } from "./tooltip.svelte";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLSpanElement>> & {
    children: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
  const ctx = getTooltipContext();
</script>

<span
  bind:this={rest.ref}
  role="tooltip"
  id={ctx.contentId}
  data-slot="tooltip-content"
  class={cn(
    "bg-popover text-popover-foreground border-border-strong z-50 inline-flex max-w-xs items-center gap-1 rounded-md border px-2.5 py-1 text-xs font-medium shadow-elevated",
    "animate-in fade-in-0 duration-150",
    className,
  )}
  {...rest}
>
  {#if children}{@render children()}{/if}
</span>
