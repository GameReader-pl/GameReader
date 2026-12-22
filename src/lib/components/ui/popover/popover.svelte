<script lang="ts" module>
  import { computePosition, autoUpdate, flip, shift, offset, arrow } from "@floating-ui/dom";
  import { cn } from "#lib/utils.ts";

  export type PopoverPlacement =
    | "top"
    | "top-start"
    | "top-end"
    | "bottom"
    | "bottom-start"
    | "bottom-end"
    | "left"
    | "left-start"
    | "left-end"
    | "right"
    | "right-start"
    | "right-end";
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";
  import { fromAction } from "svelte/attachments";
  import { portal } from "#lib/actions/portal.ts";

  type Props = {
    open?: boolean;
    onClose?: () => void;
    placement?: PopoverPlacement;
    offset?: number;
    matchWidth?: boolean;
    arrow?: boolean;
    ariaLabel?: string;
    /** Explicit trigger element. Use when focus moves into the popover before
     *  floating-ui resolves the anchor, so `document.activeElement` would name
     *  a swatch instead of the trigger. */
    anchor?: HTMLElement | null;
    /** Renders in `document.body`, for a trigger inside a size container or a
     *  drag region. Content then inherits no styles from the trigger's parents. */
    portaled?: boolean;
    children: Snippet;
    class?: string;
  };

  let {
    open = $bindable(false),
    onClose,
    placement = "bottom-start",
    offset: offsetDistance = 8,
    matchWidth = false,
    arrow: showArrow = false,
    ariaLabel,
    anchor = null,
    portaled = false,
    children,
    class: className = "",
  }: Props = $props();

  let contentEl: HTMLDivElement | undefined = $state();
  let arrowEl: HTMLDivElement | undefined = $state();
  let cleanupAuto: (() => void) | null = null;
  let cleanupListeners: (() => void) | null = null;

  function getAnchor(): HTMLElement {
    if (anchor) return anchor;
    if (!contentEl) return document.body;
    const anchorId = contentEl.getAttribute("data-anchor");
    if (anchorId) {
      const found = document.getElementById(anchorId);
      if (found) return found;
    }
    const active = document.activeElement;
    if (active instanceof HTMLElement) return active;
    return document.body;
  }

  function apply(pos: Awaited<ReturnType<typeof computePosition>>) {
    if (!contentEl) return;
    Object.assign(contentEl.style, {
      position: pos.strategy,
      top: `${pos.y}px`,
      left: `${pos.x}px`,
    });
    if (matchWidth) {
      const anchor = getAnchor();
      contentEl.style.minWidth = `${anchor.getBoundingClientRect().width}px`;
    }
    if (showArrow && arrowEl && pos.middlewareData.arrow) {
      const { x: ax, y: ay } = pos.middlewareData.arrow;
      const side = pos.placement.split("-")[0];
      const staticSide: Record<string, string> = {
        top: "bottom",
        bottom: "top",
        left: "right",
        right: "left",
      };
      arrowEl.style.left = ax != null ? `${ax}px` : "";
      arrowEl.style.top = ay != null ? `${ay}px` : "";
      arrowEl.style.right = "";
      arrowEl.style.bottom = "";
      arrowEl.style[staticSide[side] as "top" | "bottom" | "left" | "right"] = "-4px";
    }
  }

  function teardown() {
    cleanupAuto?.();
    cleanupAuto = null;
    cleanupListeners?.();
    cleanupListeners = null;
  }

  function setup() {
    if (!contentEl) return;
    const anchor = getAnchor();
    const middleware = [offset(offsetDistance), flip(), shift({ padding: 8 })];
    if (showArrow) middleware.push(arrow({ element: arrowEl!, padding: 6 }));
    cleanupAuto = autoUpdate(anchor, contentEl, async () => {
      const pos = await computePosition(anchor, contentEl!, {
        placement,
        middleware,
        strategy: "fixed",
      });
      apply(pos);
    });
  }

  function setupListeners() {
    function onPointerDown(e: MouseEvent) {
      if (!contentEl) return;
      const target = e.target as Node;
      if (contentEl.contains(target)) return;
      const anchor = getAnchor();
      if (anchor.contains(target)) return;
      onClose?.();
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose?.();
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKey);
    cleanupListeners = () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKey);
    };
  }

  $effect(() => {
    void open;
    void placement;
    void offsetDistance;
    void anchor;
    teardown();
    if (open) {
      queueMicrotask(() => {
        setup();
        setupListeners();
      });
    }
  });

  onMount(() => teardown);
</script>

{#if open}
  <div
    bind:this={contentEl}
    {@attach portaled && fromAction(portal, () => undefined)}
    role="dialog"
    aria-modal="false"
    aria-label={ariaLabel}
    class={cn(
      "grain-overlay bg-popover text-popover-foreground border-border-strong z-50 overflow-hidden rounded-lg border shadow-elevated",
      "animate-in fade-in-0 zoom-in-95 duration-150",
      className,
    )}
  >
    {@render children()}
    {#if showArrow}
      <div
        bind:this={arrowEl}
        class="bg-popover border-border-strong absolute h-2 w-2 rotate-45 border-b border-r"
      ></div>
    {/if}
  </div>
{/if}
