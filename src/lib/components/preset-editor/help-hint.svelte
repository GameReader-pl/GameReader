<script lang="ts">
  import { CircleHelp } from "@lucide/svelte";
  import { autoUpdate, computePosition, flip, offset, shift } from "@floating-ui/dom";
  import { portal } from "#lib/actions/portal.ts";

  type Props = {
    /** What the help is about, e.g. `Maska kolorów napisów`. */
    topic: string;
    text: string;
  };

  let { topic, text }: Props = $props();

  // One tooltip, shown at once on hover or keyboard focus and hidden on
  // leave, blur or Escape. No click state: a click never opens a second copy.
  let open = $state(false);
  let placed = $state(false);
  let anchor = $state<HTMLButtonElement | null>(null);
  let tip = $state<HTMLDivElement | null>(null);
  const tipId = `help-hint-${Math.random().toString(36).slice(2, 9)}`;

  $effect(() => {
    const reference = anchor;
    const floating = tip;
    if (!open || !reference || !floating) return;
    placed = false;
    return autoUpdate(reference, floating, async () => {
      const pos = await computePosition(reference, floating, {
        placement: "bottom-start",
        strategy: "fixed",
        middleware: [offset(6), flip(), shift({ padding: 8 })],
      });
      Object.assign(floating.style, { left: `${pos.x}px`, top: `${pos.y}px` });
      placed = true;
    });
  });

  function show() {
    open = true;
  }

  function hide() {
    open = false;
  }
</script>

<button
  bind:this={anchor}
  type="button"
  class="text-foreground-muted hover:text-foreground focus-visible:ring-ring/60 -m-1 inline-flex size-6 shrink-0 cursor-help items-center justify-center rounded-full outline-none transition-colors focus-visible:ring-2"
  aria-label="Pomoc: {topic}"
  aria-describedby={open ? tipId : undefined}
  onpointerenter={show}
  onpointerleave={hide}
  onfocus={show}
  onblur={hide}
  onkeydown={(e) => {
    if (e.key === "Escape") hide();
  }}
>
  <CircleHelp class="size-3.5" aria-hidden="true" />
</button>

{#if open}
  <div
    use:portal
    bind:this={tip}
    id={tipId}
    role="tooltip"
    class="bg-popover text-popover-foreground border-border-strong shadow-elevated pointer-events-none fixed top-0 left-0 z-50 w-64 max-w-[calc(100vw-1rem)] rounded-md border p-2.5 text-xs leading-snug"
    style:visibility={placed ? "visible" : "hidden"}
  >
    {text}
  </div>
{/if}
