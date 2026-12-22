<script lang="ts">
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
</script>

<div
  data-slot="sheet-header"
  class={cn("flex flex-col gap-2 px-6 pt-6 text-left", className)}
  {...rest}
>
  {#if children}{@render children()}{/if}
</div>
