<script lang="ts" module>
  import { getContext, setContext, type Snippet } from "svelte";

  export type TooltipContext = {
    contentId: string;
  };

  const CTX = Symbol("tooltip-context");
  export function getTooltipContext(): TooltipContext {
    const ctx = getContext<TooltipContext>(CTX);
    if (!ctx) throw new Error("Tooltip.Trigger / Content must be inside Tooltip.Root");
    return ctx;
  }

  export type RootProps = {
    children?: Snippet;
    delay?: number;
  };
</script>

<script lang="ts">
  let { children }: RootProps = $props();

  const contentId = `tooltip-${Math.random().toString(36).slice(2, 9)}`;

  setContext(CTX, { contentId });
</script>

{#if children}{@render children()}{/if}
