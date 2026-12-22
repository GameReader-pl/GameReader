<script lang="ts">
  import { getSheetContext } from "./sheet.svelte";
  import { portal, lockBodyScroll } from "$lib/actions/portal.js";
  import { trapFocus } from "$lib/actions/trap-focus.js";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import X from "@lucide/svelte/icons/x";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    side?: "right" | "left";
    class?: string;
    showClose?: boolean;
    children?: Snippet;
  };

  let {
    side = "right",
    class: className,
    showClose = true,
    ref = $bindable(null),
    children,
    ...rest
  }: Props = $props();

  const ctx = getSheetContext();

  const slideClass = $derived(
    side === "left"
      ? "left-0 top-0 h-full w-sm max-w-[90vw] animate-in slide-in-from-left-full"
      : "right-0 top-0 h-full w-sm max-w-[90vw] animate-in slide-in-from-right-full",
  );

  $effect(() => {
    if (typeof document === "undefined") return;
    lockBodyScroll(ctx.open);
    if (!ctx.open) return;
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        ctx.setOpen(false);
      }
    }
    document.addEventListener("keydown", onKey);
    return () => {
      lockBodyScroll(false);
      document.removeEventListener("keydown", onKey);
    };
  });
</script>

{#if ctx.open}
  <div use:portal class="fixed inset-0 z-50" aria-hidden="false">
    <div
      class="absolute inset-0"
      style="background-color: oklch(0 0 0 / 0.72);"
      onclick={() => ctx.setOpen(false)}
      role="presentation"
    ></div>

    <div
      bind:this={ref}
      use:trapFocus={{ active: true }}
      role="dialog"
      aria-modal="true"
      aria-labelledby={ctx.titleId}
      aria-describedby={ctx.descriptionId}
      tabindex={-1}
      class={cn(
        "grain-overlay bg-popover text-popover-foreground border-border-strong fixed z-10 flex flex-col border-l shadow-elevated",
        "duration-300 ease-out",
        slideClass,
        className,
      )}
      {...rest}
    >
      {#if children}{@render children()}{/if}
      {#if showClose}
        <button
          type="button"
          onclick={() => ctx.setOpen(false)}
          aria-label="Zamknij"
          style="position: absolute; top: 1rem; right: 1rem; z-index: 20;"
          class="text-foreground-muted hover:bg-surface hover:text-foreground inline-flex size-8 items-center justify-center rounded outline-none transition-colors"
        >
          <X class="size-4" />
        </button>
      {/if}
    </div>
  </div>
{/if}
