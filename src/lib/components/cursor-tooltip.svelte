<script lang="ts">
  import { onMount } from "svelte";

  type TooltipData = {
    text: string;
    x: number;
    y: number;
  };

  let tooltip = $state<TooltipData | null>(null);
  let tooltipRef = $state<HTMLDivElement | null>(null);
  let timeoutId: ReturnType<typeof setTimeout> | null = null;
  let pendingText: string | null = null;
  let hidden = false;
  let rafId: number | null = null;
  let targetX = 0;
  let targetY = 0;
  const DELAY_MS = 1000;

  function applyPosition() {
    if (!tooltipRef) return;
    tooltipRef.style.transform = `translate3d(${targetX + 12}px, ${targetY + 12}px, 0)`;
  }

  function onMouseMove(e: MouseEvent) {
    if (hidden || !tooltip) return;
    targetX = e.clientX;
    targetY = e.clientY;
    if (rafId !== null) return;
    rafId = requestAnimationFrame(() => {
      rafId = null;
      if (tooltip) applyPosition();
    });
  }

  function onMouseOver(e: MouseEvent) {
    if (hidden) return;
    const target = e.target as HTMLElement | null;
    if (!target) return;
    const tip = target.closest("[data-tooltip]")?.getAttribute("data-tooltip");
    if (tip) {
      pendingText = tip;
      targetX = e.clientX;
      targetY = e.clientY;
      if (timeoutId) clearTimeout(timeoutId);
      timeoutId = setTimeout(() => {
        if (pendingText) {
          tooltip = { text: pendingText, x: targetX, y: targetY };
        }
      }, DELAY_MS);
    }
  }

  function onMouseOut(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    if (!target) return;
    if (target.closest("[data-tooltip]")) {
      if (timeoutId) {
        clearTimeout(timeoutId);
        timeoutId = null;
      }
      pendingText = null;
      tooltip = null;
    }
  }

  function onVisibilityChange() {
    hidden = document.hidden;
    if (hidden) {
      if (timeoutId) {
        clearTimeout(timeoutId);
        timeoutId = null;
      }
      pendingText = null;
      tooltip = null;
    }
  }

  onMount(() => {
    hidden = document.hidden;
    document.addEventListener("pointermove", onMouseMove, { passive: true });
    document.addEventListener("mouseover", onMouseOver, { passive: true });
    document.addEventListener("mouseout", onMouseOut, { passive: true });
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      document.removeEventListener("pointermove", onMouseMove);
      document.removeEventListener("mouseover", onMouseOver);
      document.removeEventListener("mouseout", onMouseOut);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      if (rafId !== null) cancelAnimationFrame(rafId);
      if (timeoutId) clearTimeout(timeoutId);
    };
  });
</script>

{#if tooltip}
  <div
    bind:this={tooltipRef}
    class="pointer-events-none fixed top-0 left-0 z-[9999] max-w-xs rounded-md bg-background-elevated border-border text-foreground border px-2 py-1 text-xs shadow-elevated"
    style="transform: translate3d({tooltip.x + 12}px, {tooltip.y + 12}px, 0);"
    role="tooltip"
  >
    {tooltip.text}
  </div>
{/if}
