<script lang="ts">
  import { getDialogContext } from "./dialog.svelte";
  import { portal } from "$lib/actions/portal.js";
  import { lockBodyScroll } from "$lib/actions/portal.js";
  import { trapFocus } from "$lib/actions/trap-focus.js";
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import X from "@lucide/svelte/icons/x";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    showClose?: boolean;
    class?: string;
    children?: Snippet;
  };

  let {
    showClose = true,
    class: className,
    ref = $bindable(null),
    children,
    ...rest
  }: Props = $props();

  const ctx = getDialogContext();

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
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center p-4"
    aria-hidden="false"
  >
    <div
      class="fixed inset-0"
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
        "grain-overlay bg-popover text-popover-foreground border-border-strong relative z-10 grid w-full max-w-lg gap-4 rounded-lg border p-6 shadow-elevated",
        "animate-in fade-in-0 zoom-in-95 duration-200",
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
