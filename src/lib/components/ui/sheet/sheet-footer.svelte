<script lang="ts">
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
</script>

<div
  data-slot="sheet-footer"
  class={cn("mt-auto flex flex-col-reverse gap-2 px-6 py-6 sm:flex-row sm:justify-end", className)}
  {...rest}
>
  {#if children}{@render children()}{/if}
</div>
