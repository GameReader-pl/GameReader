<script lang="ts">
  import { getSheetContext } from "./sheet.svelte";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLParagraphElement>> & {
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
  const ctx = getSheetContext();
</script>

<p
  id={ctx.descriptionId}
  data-slot="sheet-description"
  class={cn("text-foreground-muted text-sm leading-relaxed", className)}
  {...rest}
>
  {#if children}{@render children()}{/if}
</p>
