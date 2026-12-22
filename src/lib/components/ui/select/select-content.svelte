<script lang="ts">
  import { getSelectContext } from "./select.svelte";
  import { cn, type WithElementRef } from "#lib/utils.ts";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    children?: Snippet;
    class?: string;
    /** Show a down-arrow hint when the list overflows (more items than fit). */
    scrollHint?: boolean;
  };

  let {
    children,
    class: className,
    scrollHint = false,
    ref = $bindable(null),
    ...rest
  }: Props = $props();

  const ctx = getSelectContext();

  let popEl: HTMLDivElement | undefined = $state();
  let cleanupListeners: (() => void) | null = null;
  let queryBuf = $state("");
  let queryTimer: ReturnType<typeof setTimeout> | null = null;
  let canScrollDown = $state(false);
  let hintTop = $state(0);
  let hintLeft = $state(0);
  let hintWidth = $state(0);

  function updateScrollHint() {
    if (!popEl) return;
    canScrollDown = popEl.scrollHeight > popEl.clientHeight + popEl.scrollTop + 1;
    const rect = popEl.getBoundingClientRect();
    hintTop = rect.bottom;
    hintLeft = rect.left;
    hintWidth = rect.width;
  }

  function teardown() {
    cleanupListeners?.();
    cleanupListeners = null;
    if (popEl) popEl.style.cssText = "";
  }

  function place() {
    if (!ctx.triggerEl || !popEl) return;
    const rect = ctx.triggerEl.getBoundingClientRect();
    if (rect.width === 0) return;
    const style = getComputedStyle(popEl);
    const cssMin = parseFloat(style.minWidth) || 0;
    const minWidth = Math.max(rect.width, cssMin);
    popEl.style.position = "fixed";
    popEl.style.top = `${rect.bottom + 4}px`;
    popEl.style.left = `${rect.left}px`;
    popEl.style.right = "auto";
    popEl.style.transform = "none";
    popEl.style.minWidth = `${minWidth}px`;
    popEl.style.maxWidth = "90vw";
    popEl.style.zIndex = "9999";
  }

  function highlightNext(delta: number) {
    if (ctx.options.length === 0) return;
    let i = ctx.highlightedIndex < 0 ? (delta > 0 ? -1 : 0) : ctx.highlightedIndex;
    for (let n = 0; n < ctx.options.length; n++) {
      i = (i + delta + ctx.options.length) % ctx.options.length;
      if (!ctx.options[i].disabled) {
        ctx.setHighlighted(i);
        scrollIntoView(i);
        return;
      }
    }
  }

  function selectHighlighted() {
    const i = ctx.highlightedIndex;
    if (i < 0 || i >= ctx.options.length) return;
    const opt = ctx.options[i];
    if (opt.disabled) return;
    ctx.setValue(opt.value);
  }

  function scrollIntoView(i: number) {
    if (!popEl) return;
    const el = popEl.querySelector<HTMLElement>(`[data-opt-index="${i}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      ctx.setOpen(false);
      ctx.triggerEl?.focus();
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      highlightNext(1);
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      highlightNext(-1);
      return;
    }
    if (e.key === "Home") {
      e.preventDefault();
      ctx.setHighlighted(ctx.options.findIndex((o) => !o.disabled));
      return;
    }
    if (e.key === "End") {
      e.preventDefault();
      let i = ctx.options.length - 1;
      while (i > 0 && ctx.options[i].disabled) i--;
      ctx.setHighlighted(i);
      return;
    }
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      selectHighlighted();
      return;
    }
    if (e.key === "Tab") {
      ctx.setOpen(false);
      return;
    }
    if (e.key.length === 1 && /\S/.test(e.key)) {
      e.preventDefault();
      queryBuf += e.key.toLowerCase();
      if (queryTimer) clearTimeout(queryTimer);
      queryTimer = setTimeout(() => (queryBuf = ""), 600);
      const i = ctx.options.findIndex(
        (o) => !o.disabled && o.label.toLowerCase().startsWith(queryBuf),
      );
      if (i >= 0) {
        ctx.setHighlighted(i);
        scrollIntoView(i);
      }
    }
  }

  $effect(() => {
    if (!ctx.open) {
      teardown();
      return;
    }
    if (!popEl || !ctx.triggerEl) return;
    place();
    popEl.focus({ preventScroll: true });
    const onPointer = (e: MouseEvent) => {
      if (!popEl || !ctx.triggerEl) return;
      const target = e.target as Node;
      if (popEl.contains(target)) return;
      if (ctx.triggerEl.contains(target)) return;
      ctx.setOpen(false);
    };
    document.addEventListener("mousedown", onPointer);
    cleanupListeners = () => document.removeEventListener("mousedown", onPointer);
  });

  $effect(() => {
    if (!ctx.open || !scrollHint || !popEl) return;
    const el = popEl;
    updateScrollHint();
    const onScroll = () => updateScrollHint();
    el.addEventListener("scroll", onScroll, { passive: true });
    const ro = new ResizeObserver(updateScrollHint);
    ro.observe(el);
    return () => {
      el.removeEventListener("scroll", onScroll);
      ro.disconnect();
    };
  });

  onMount(() => teardown);
</script>

{#if ctx.open}
  <div
    bind:this={popEl}
    bind:this={ctx.contentEl}
    role="listbox"
    id={ctx.listboxId}
    aria-labelledby={ctx.triggerId}
    tabindex={-1}
    onkeydown={onKey}
    data-slot="select-content"
    class={cn(
      "grain-overlay bg-popover text-popover-foreground border-border-strong z-50 max-h-72 min-w-36 overflow-y-auto rounded-lg border p-1 shadow-elevated",
      "animate-in fade-in-0 zoom-in-95 duration-150",
      "scrollbar-thin",
      className,
    )}
    {...rest}
  >
    {#if children}{@render children()}{/if}
  </div>
  {#if scrollHint && canScrollDown}
    <div
      class="pointer-events-none fixed z-[10000] flex justify-center"
      style="top: calc({hintTop}px - 20px); left: {hintLeft}px; width: {hintWidth}px"
    >
      <span class="bg-popover/80 rounded-full px-1.5 py-0.5 backdrop-blur-sm">
        <ChevronDown class="text-foreground-muted size-3.5 animate-bounce" />
      </span>
    </div>
  {/if}
{/if}
