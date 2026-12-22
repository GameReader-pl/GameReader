<script lang="ts" module>
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";

  export type CardProps = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    interactive?: boolean;
    elevation?: 1 | 2 | 3;
  };
</script>

<script lang="ts">
  let {
    class: className,
    interactive = false,
    elevation = 1,
    ref = $bindable(null),
    children,
    ...restProps
  }: CardProps = $props();

  const elevationClass = $derived(
    elevation === 3 ? "shadow-elevated" : elevation === 2 ? "shadow-md" : "shadow-sm",
  );
</script>

<div
  bind:this={ref}
  data-slot="card"
  data-elevation={elevation}
  class={cn(
    "bg-card text-card-foreground rounded-lg border border-border transition-base",
    elevationClass,
    interactive && "hover:border-border-strong hover:bg-surface/40 cursor-pointer",
    className,
  )}
  {...restProps}
>
  {@render children?.()}
</div>
