<script lang="ts" generics="T">
  import { cn, type WithElementRef } from "$lib/utils.js";
  import type { HTMLAttributes } from "svelte/elements";
  import type { Snippet } from "svelte";

  type Props = WithElementRef<HTMLAttributes<HTMLDivElement>> & {
    /** Full (unwindowed) item list. */
    items: T[];
    /** Fixed height of every row, in pixels. */
    rowHeight: number;
    /** Stable per-row key, same contract as the `(expr)` in a keyed `{#each}`. */
    getKey: (item: T, index: number) => string | number;
    /** Extra rows rendered above/below the visible window so fast scrolling
     * doesn't flash empty space before the next frame renders. */
    overscan?: number;
    /** Renders one row; receives the item and its index into `items`. */
    row: Snippet<[item: T, index: number]>;
  };

  let {
    items,
    rowHeight,
    getKey,
    overscan = 6,
    row,
    class: className,
    ref = $bindable(null),
    ...restProps
  }: Props = $props();

  let scrollTop = $state(0);
  let viewportH = $state(0);

  const start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  const end = $derived(
    Math.min(items.length, start + Math.ceil(viewportH / rowHeight) + overscan * 2),
  );
  const slice = $derived(items.slice(start, end));

  function onScroll(e: Event) {
    scrollTop = (e.currentTarget as HTMLDivElement).scrollTop;
  }

  // Reachable through `bind:this`. Assigning `scrollTop` fires the native
  // scroll event, which updates the window above; the browser clamps the
  // value at the end of the scroll range so the last row stays visible.
  export function scrollToIndex(index: number) {
    if (!ref) return;
    ref.scrollTop = Math.max(0, Math.min(index, items.length - 1)) * rowHeight;
  }

  // The window fills whatever height the caller's `class` gives the
  // viewport (a fixed height or a flex-1 pane), so the visible row count
  // adapts instead of being guessed once at mount.
  //
  // The measurement is clamped to the window height, which is not a
  // cosmetic bound but the component's safety net. A caller that sizes the
  // viewport with `flex-1` gets its height from an ancestor; if any ancestor
  // in that chain loses its own height constraint, the viewport's height
  // resolves to `auto` and — because it contains the full-length spacer —
  // `clientHeight` silently becomes `items.length * rowHeight`. Feeding that
  // back in would compute a window covering every row and render the entire
  // list, i.e. exactly the failure this component exists to prevent, from a
  // one-class layout change nowhere near this file. A scroll viewport can
  // never usefully be taller than the window, so clamping there turns that
  // regression into a visibly wrong layout instead of a frozen tab.
  $effect(() => {
    if (!ref) return;
    const measure = () => {
      if (ref) viewportH = Math.min(ref.clientHeight, window.innerHeight);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(ref);
    measure();
    return () => observer.disconnect();
  });
</script>

<!--
  The spacer is absolutely positioned, not an in-flow block with an explicit
  height. `overflow-y-auto` only establishes a scroll container if the viewport
  has a definite height of its own; an in-flow child of `items.length *
  rowHeight` instead makes the viewport's *auto* height equal that full length,
  which then propagates up through every ancestor that sizes itself with
  `min-height: min-content` (see `pack-studio.css`). The stage grows to the
  whole list, the studio body becomes the scroller, and the component measures
  its own viewport as the entire spacer (clamped to `window.innerHeight`) and
  paints one window's worth of rows at the top of a multi-million-pixel void:
  roughly 34 rows followed by empty space for the remaining 199,966. Taking the
  spacer out of flow breaks that chain at its source — the spacer still gives
  the scroll container its full scrollable range, but contributes no intrinsic
  height to the viewport or to any ancestor, so the list windows against the
  height it was actually given and the element itself is what scrolls.
-->
<div
  bind:this={ref}
  onscroll={onScroll}
  class={cn("relative overflow-y-auto", className)}
  {...restProps}
>
  <div class="absolute inset-x-0 top-0" style="height: {items.length * rowHeight}px;">
    {#each slice as item, i (getKey(item, start + i))}
      {@const index = start + i}
      <div class="absolute inset-x-0" style="top: {index * rowHeight}px; height: {rowHeight}px;">
        {@render row(item, index)}
      </div>
    {/each}
  </div>
</div>
