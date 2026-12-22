<script lang="ts">
  import { cn } from "#lib/utils.ts";

  type Props = { text: string; class?: string };
  let { text, class: className = "" }: Props = $props();

  /**
   * The longest text shown whole. Collapsing takes three lines plus the toggle,
   * so a fourth line costs the same height as the button that would hide it.
   */
  const MAX_FULL_LINES = 4;

  const id = $props.id();
  let paragraph = $state<HTMLParagraphElement | null>(null);
  let expanded = $state(false);
  let overflows = $state(false);

  // `scrollHeight` is the height of the whole text whether or not it is
  // clamped, so an expanded text that fits again after the window grows also
  // loses its toggle.
  function measure() {
    if (!paragraph) return;
    const lineHeight = parseFloat(getComputedStyle(paragraph).lineHeight);
    overflows = paragraph.scrollHeight > lineHeight * MAX_FULL_LINES + 1;
  }

  $effect(() => {
    if (!paragraph) return;
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(paragraph);
    return () => observer.disconnect();
  });
</script>

<!-- Long text collapses to three lines with a toggle; short text is shown whole. -->
<div class={cn("flex min-w-0 flex-col items-start gap-1", className)}>
  <p
    {id}
    bind:this={paragraph}
    class={cn(
      "text-foreground-muted max-w-[90ch] text-sm leading-relaxed wrap-anywhere",
      overflows && !expanded && "line-clamp-3",
    )}
  >
    {text}
  </p>
  {#if overflows}
    <button
      type="button"
      class="text-accent-ink rounded-sm py-0.5 text-sm font-medium underline-offset-4 hover:underline"
      aria-expanded={expanded}
      aria-controls={id}
      onclick={() => (expanded = !expanded)}
    >
      {expanded ? "Pokaż mniej" : "Pokaż więcej"}
    </button>
  {/if}
</div>
