<script lang="ts">
  import { getMenuContext } from "./menu.svelte";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import { portal } from "#lib/actions/portal.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    align?: "start" | "end" | "center";
    children?: Snippet;
    class?: string;
  };

  let { children, class: className, ref = $bindable(null), ...rest }: Props = $props();

  const ctx = getMenuContext();

  let popEl: HTMLDivElement | undefined = $state();
  let cleanupListeners: (() => void) | null = null;

  type MenuPosition = {
    position: "fixed";
    top: string;
    left: string;
    right: string;
    transform: string;
    minWidth: string;
    zIndex: string;
  };

  const position = $derived.by<MenuPosition | null>(() => {
    if (!ctx.open || !ctx.triggerEl) return null;
    const rect = ctx.triggerEl.getBoundingClientRect();
    if (rect.width === 0) return null;
    return {
      position: "fixed",
      top: `${rect.bottom + 4}px`,
      bottom: "auto",
      left: `${rect.left}px`,
      right: "auto",
      transform: "none",
      minWidth: `${rect.width}px`,
      zIndex: "9999",
    };
  });

  $effect(() => {
    if (!ctx.open) {
      cleanupListeners?.();
      cleanupListeners = null;
      return;
    }
    if (!popEl) return;
    const onPointer = (e: MouseEvent) => {
      if (!popEl || !ctx.triggerEl) return;
      const target = e.target as Node;
      if (popEl.contains(target)) return;
      if (ctx.triggerEl.contains(target)) return;
      ctx.setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") ctx.setOpen(false);
    };
    document.addEventListener("mousedown", onPointer);
    document.addEventListener("keydown", onKey);
    cleanupListeners = () => {
      document.removeEventListener("mousedown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  });
</script>

{#if ctx.open && position}
  <div
    bind:this={popEl}
    bind:this={ctx.contentEl}
    role="menu"
    aria-labelledby={ctx.triggerId}
    data-slot="menu-content"
    use:portal
    style={`position: ${position.position}; top: ${position.top}; left: ${position.left}; right: ${position.right}; transform: ${position.transform}; min-width: ${position.minWidth}; z-index: ${position.zIndex};`}
    class={cn(
      "grain-overlay bg-popover text-popover-foreground border-border-strong z-50 max-h-72 overflow-y-auto rounded-lg border p-1 shadow-elevated",
      "animate-in fade-in-0 zoom-in-95 duration-150",
      "scrollbar-thin",
      className,
    )}
    {...rest}
  >
    {#if children}{@render children()}{/if}
  </div>
{/if}
