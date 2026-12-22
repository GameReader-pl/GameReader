<script lang="ts" module>
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";

  export type ProgressProps = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    value?: number | null;
    max?: number;
    indeterminate?: boolean;
  };
</script>

<script lang="ts">
  let {
    class: className,
    value = 0,
    max = 100,
    indeterminate = false,
    ref = $bindable(null),
    ...restProps
  }: ProgressProps = $props();

  const pct = $derived(
    indeterminate || value == null ? null : Math.max(0, Math.min(100, (value / max) * 100)),
  );
</script>

<div
  bind:this={ref}
  data-slot="progress"
  role="progressbar"
  aria-valuemin={0}
  aria-valuemax={max}
  aria-valuenow={value ?? undefined}
  class={cn("bg-surface relative h-1.5 w-full overflow-hidden rounded-full", className)}
  {...restProps}
>
  {#if indeterminate}
    <div
      class="bg-accent absolute inset-y-0 left-0 w-1/3 animate-[progress-indeterminate_1.4s_ease-in-out_infinite] rounded-full"
      style="background: linear-gradient(90deg, var(--accent), var(--accent-hover));"
    ></div>
  {:else}
    <div
      class="h-full rounded-full transition-[width] duration-300 ease-out"
      style="width: {pct}%; background: linear-gradient(90deg, var(--accent), var(--accent-hover));"
    ></div>
  {/if}
</div>
