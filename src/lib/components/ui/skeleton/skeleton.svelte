<script lang="ts">
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>>;

  let { class: className, ref = $bindable(null), ...restProps }: Props = $props();
</script>

<div
  bind:this={ref}
  class={cn(
    "bg-surface relative overflow-hidden rounded-md",
    "after:absolute after:inset-0 after:-translate-x-full after:bg-gradient-to-r after:from-transparent after:via-foreground-subtle/10 after:to-transparent",
    "after:animate-[shimmer_1.5s_ease-in-out_infinite]",
    className,
  )}
  {...restProps}
></div>
