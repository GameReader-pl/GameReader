<script lang="ts">
  import ChevronDown from "@lucide/svelte/icons/chevron-down";

  type Props = {
    /** Container to scan for scrollable descendants (and itself). */
    root?: HTMLElement | null;
  };

  let { root }: Props = $props();

  // Sits at the bottom of the pane that scrolls, not of the window.
  let position = $state<{
    left: number;
    width: number;
    bottom: number;
    surface: string;
  } | null>(null);
  const MIN_OVERFLOW = 64;

  function isScrollable(el: HTMLElement): boolean {
    const rect = el.getBoundingClientRect();
    if (rect.height === 0 || rect.width === 0) return false;
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") return false;
    return /auto|scroll/.test(style.overflowY);
  }

  function hasOverflow(el: HTMLElement): boolean {
    return el.scrollHeight > el.clientHeight + el.scrollTop + MIN_OVERFLOW;
  }

  function isBigEnough(el: HTMLElement): boolean {
    if (!root) return false;
    return el.clientHeight >= root.clientHeight * 0.5;
  }

  /** The colour behind the pane's content, so the fade blends into it. */
  function surfaceOf(el: HTMLElement): string {
    for (let node: HTMLElement | null = el; node; node = node.parentElement) {
      const color = getComputedStyle(node).backgroundColor;
      if (color && color !== "transparent" && !/[,/] ?0\)$/.test(color)) return color;
    }
    return "var(--background)";
  }

  function update() {
    if (!root) {
      position = null;
      return;
    }
    const targets = [root, ...Array.from(root.querySelectorAll<HTMLElement>("*"))].filter(
      (el) => isScrollable(el) && isBigEnough(el),
    );
    const pane = targets.find(hasOverflow);
    if (!pane) {
      position = null;
      return;
    }
    const rect = pane.getBoundingClientRect();
    position = {
      left: rect.left + pane.clientLeft,
      // Leaves the scrollbar uncovered.
      width: pane.clientWidth,
      bottom: window.innerHeight - rect.bottom,
      surface: surfaceOf(pane),
    };
  }

  $effect(() => {
    if (!root) {
      position = null;
      return;
    }
    update();

    const onScrollCapture = (e: Event) => {
      const target = e.target;
      if (target instanceof HTMLElement && (target === root || root.contains(target))) {
        update();
      }
    };

    const ro = new ResizeObserver(update);
    ro.observe(root);

    const mo = new MutationObserver(update);
    mo.observe(root, { childList: true, subtree: true });
    // The fade copies the pane's colour, which the theme class changes.
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });

    document.addEventListener("scroll", onScrollCapture, { passive: true, capture: true });

    return () => {
      document.removeEventListener("scroll", onScrollCapture, { capture: true });
      ro.disconnect();
      mo.disconnect();
    };
  });
</script>

{#if position}
  <div
    class="pointer-events-none fixed z-30 flex h-10 items-end justify-center pb-1"
    style="left: {position.left}px; width: {position.width}px; bottom: {position.bottom}px; background: linear-gradient(to top, {position.surface} 55%, transparent)"
    aria-hidden="true"
  >
    <ChevronDown class="text-foreground-muted size-5" />
  </div>
{/if}
