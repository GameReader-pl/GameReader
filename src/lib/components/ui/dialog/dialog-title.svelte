<script lang="ts">
  import { getDialogContext } from "./dialog.svelte";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
  const ctx = getDialogContext();
</script>

<div
  id={ctx.titleId}
  data-slot="dialog-title"
  class={cn("text-heading-md text-foreground pr-8 leading-none", className)}
  {...rest}
>
  {#if children}{@render children()}{/if}
</div>
