<script lang="ts">
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLLabelAttributes } from "svelte/elements";

  type Props = WithElementRef<HTMLLabelAttributes>;

  let { class: className, ref = $bindable(null), children, ...restProps }: Props = $props();
</script>

<label
  bind:this={ref}
  class={cn("text-foreground text-sm leading-none font-medium select-none", className)}
  {...restProps}
>
  {@render children?.()}
</label>
