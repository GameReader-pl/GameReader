<script lang="ts">
  import { cn } from "#lib/utils.ts";
  import type { Snippet } from "svelte";

  type Props = {
    keys: string[];
    separator?: string;
    class?: string;
    children?: Snippet;
  };

  let { keys, separator = "+", class: className = "", children }: Props = $props();
</script>

<span
  class={cn(
    "text-foreground-subtle inline-flex items-center gap-0.5 text-[11px] font-mono",
    className,
  )}
>
  {#if children}{@render children()}{:else}
    {#each keys as k, i (i)}
      {#if i > 0}<span class="opacity-50">{separator}</span>{/if}
      <kbd
        class="bg-surface border-border text-foreground-muted inline-flex h-4 min-w-4 items-center justify-center rounded border px-1 leading-none"
      >
        {k}
      </kbd>
    {/each}
  {/if}
</span>
