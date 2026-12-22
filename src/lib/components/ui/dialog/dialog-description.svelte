<script lang="ts">
  import { getDialogContext } from "./dialog.svelte";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLParagraphElement>> & {
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ...rest }: Props = $props();
  const ctx = getDialogContext();
</script>

<p
  id={ctx.descriptionId}
  data-slot="dialog-description"
  class={cn("text-foreground-muted text-sm leading-relaxed", className)}
  {...rest}
>
  {#if children}{@render children()}{/if}
</p>
