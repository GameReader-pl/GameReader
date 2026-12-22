<script lang="ts">
  import { getTooltipContext } from "./tooltip.svelte";
  import { portal } from "$lib/actions/portal.js";
  import { computePosition, autoUpdate, flip, offset } from "@floating-ui/dom";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    children: Snippet;
    open?: boolean;
    placement?: "top" | "bottom" | "left" | "right";
    offset?: number;
    delay?: number;
    class?: string;
  };

  let {
    children,
    open = $bindable(false),
    placement = "top",
    offset: offsetDistance = 8,
    delay = 400,
    class: className,
    ...rest
  }: Props = $props();

  getTooltipContext();

  let anchorEl: HTMLElement | undefined = $state();
  let popEl: HTMLDivElement | undefined = $state();
  let cleanupAuto: (() => void) | null = null;
  let showTimer: ReturnType<typeof setTimeout> | null = null;
  let hideTimer: ReturnType<typeof setTimeout> | null = null;

  function show() {
    if (hideTimer) clearTimeout(hideTimer);
    if (showTimer) clearTimeout(showTimer);
    showTimer = setTimeout(() => (open = true), delay);
  }
  function hide() {
    if (showTimer) clearTimeout(showTimer);
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => (open = false), 80);
  }

  function place() {
    if (!anchorEl || !popEl) return;
    cleanupAuto?.();
    cleanupAuto = autoUpdate(anchorEl, popEl, async () => {
      if (!anchorEl || !popEl) return;
      const pos = await computePosition(anchorEl, popEl, {
        placement,
        middleware: [offset(offsetDistance), flip()],
        strategy: "fixed",
      });
      Object.assign(popEl.style, {
        position: pos.strategy,
        top: `${pos.y}px`,
        left: `${pos.x}px`,
      });
    });
  }

  $effect(() => {
    void open;
    cleanupAuto?.();
    if (open) queueMicrotask(place);
  });

  onMount(() => () => {
    cleanupAuto?.();
    if (showTimer) clearTimeout(showTimer);
    if (hideTimer) clearTimeout(hideTimer);
  });
</script>

<span
  bind:this={anchorEl}
  data-slot="tooltip-trigger-wrap"
  role="presentation"
  onmouseenter={show}
  onmouseleave={hide}
  onfocusin={show}
  onfocusout={hide}
  class="inline-flex"
>
  {@render children()}
</span>

{#if open}
  <div use:portal>
    <div bind:this={popEl} class={cn("contents", className)} {...rest}>
      {@render children()}
    </div>
  </div>
{/if}
